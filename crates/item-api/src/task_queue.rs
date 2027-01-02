//! 异步组卷任务队列（PostgreSQL 共享存储，多实例安全）。
//! §4 取消语义：取消在共享存储原子置位 cancel_requested 并清空 plan / progress；
//! worker 在每个检查点读取本地标志或共享标志后立即终止。
//! 任务 ID 由 IdGenerator 分配，状态按 school_id 隔离。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use drafftink_contracts::Actor;
use item_core::PaperService;
use item_ports::{
    Blueprint, Clock, IdGenerator, ItemError, PaperPlan, PaperTask, PaperTaskStatus,
    PaperTaskStore, SchoolId, StableId,
};
use item_storage_pg::{PgStore, UuidIds};

use crate::state::SystemClock;

pub type ApiPaperService = PaperService<PgStore, PgStore, UuidIds, SystemClock>;

/// core 组卷能力的窄端口，便于在 API 层用 mock 做取消测试。
#[async_trait]
pub trait GeneratePort: Send + Sync + 'static {
    async fn generate(
        &self,
        actor: &Actor,
        blueprint: &Blueprint,
        locked: &[StableId],
        cancel: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<PaperPlan, ItemError>;
}

#[async_trait]
impl<C, P, I, CLK> GeneratePort for PaperService<C, P, I, CLK>
where
    C: item_ports::CandidateSource + 'static,
    P: item_ports::PaperStore + 'static,
    I: IdGenerator + 'static,
    CLK: Clock + 'static,
{
    async fn generate(
        &self,
        actor: &Actor,
        blueprint: &Blueprint,
        locked: &[StableId],
        cancel: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<PaperPlan, ItemError> {
        PaperService::generate(self, actor, blueprint, locked, cancel).await
    }
}

pub struct PaperTaskQueue<G>
where
    G: GeneratePort,
{
    store: Arc<dyn PaperTaskStore>,
    /// 本实例的即时取消标志；跨实例取消由后台 poller 从共享存储同步到这里。
    cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    generator: Arc<G>,
    ids: Arc<UuidIds>,
    clock: Arc<SystemClock>,
}

impl<G> PaperTaskQueue<G>
where
    G: GeneratePort,
{
    pub fn new(generator: Arc<G>, store: Arc<dyn PaperTaskStore>) -> Self {
        Self {
            store,
            cancels: Arc::new(Mutex::new(HashMap::new())),
            generator,
            ids: Arc::new(UuidIds),
            clock: Arc::new(SystemClock),
        }
    }

    fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    /// 提交后立即写入共享存储并返回 Pending 任务；求解在后台 tokio 任务中进行。
    pub async fn submit(
        &self,
        actor: &Actor,
        blueprint: &Blueprint,
        locked: Vec<StableId>,
    ) -> Result<PaperTask, ItemError> {
        if !actor.scope.allows_school(&blueprint.school_id) {
            return Err(ItemError::ScopeDenied);
        }
        item_core::validate_blueprint(blueprint)?;

        let task_id = self.ids.new_id();
        let task = PaperTask {
            task_id: task_id.clone(),
            school_id: blueprint.school_id.clone(),
            status: PaperTaskStatus::Pending,
            progress: 0,
            plan: None,
            error_code: None,
            created_at: self.now(),
            finished_at: None,
        };
        self.store.create_task(&task).await?;

        let flag = Arc::new(AtomicBool::new(false));
        self.cancels
            .lock()
            .unwrap()
            .insert(task_id.clone(), flag.clone());

        let store = self.store.clone();
        let cancels = self.cancels.clone();
        let generator = self.generator.clone();
        let actor = actor.clone();
        let blueprint = blueprint.clone();
        let clock = self.clock.clone();
        let running_id = task_id.clone();
        let worker_flag = flag.clone();
        let created_at = task.created_at;

        tokio::spawn(async move {
            // 后台 poller：其他实例发起取消时，从共享存储同步到本地标志。
            let poller_store = store.clone();
            let poller_school = blueprint.school_id.clone();
            let poller_id = running_id.clone();
            let poller_flag = worker_flag.clone();
            let poller = tokio::spawn(async move {
                loop {
                    if poller_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    if poller_store
                        .is_cancel_requested(&poller_school, &poller_id)
                        .await
                        .unwrap_or(false)
                    {
                        poller_flag.store(true, Ordering::Relaxed);
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            });

            let mut current = PaperTask {
                task_id: running_id.clone(),
                school_id: blueprint.school_id.clone(),
                status: PaperTaskStatus::Running,
                progress: 10,
                plan: None,
                error_code: None,
                created_at,
                finished_at: None,
            };
            let _ = store.update_task(&blueprint.school_id, &current).await;

            let cancelled = {
                let flag = worker_flag.clone();
                move || flag.load(Ordering::Relaxed)
            };
            let result = generator
                .generate(&actor, &blueprint, &locked, &cancelled)
                .await;

            poller.abort();
            cancels.lock().unwrap().remove(&running_id);
            let finished_at = clock.now();

            if worker_flag.load(Ordering::Relaxed) || matches!(result, Err(ItemError::Cancelled)) {
                // 取消优先：清空 plan / progress（§4）。
                let _ = store
                    .request_cancel(&blueprint.school_id, &running_id, finished_at)
                    .await;
            } else {
                match result {
                    Ok(plan) => {
                        current.status = PaperTaskStatus::Completed;
                        current.progress = 100;
                        current.plan = Some(plan);
                    }
                    Err(err) => {
                        current.status = PaperTaskStatus::Failed;
                        current.error_code = Some(err.code().to_owned());
                    }
                }
                current.finished_at = Some(finished_at);
                // update_task 仅覆盖 pending/running，保证取消结果不被回写。
                let _ = store.update_task(&blueprint.school_id, &current).await;
            }
        });

        Ok(task)
    }

    pub async fn get(
        &self,
        school_id: &SchoolId,
        task_id: &str,
    ) -> Result<Option<PaperTask>, ItemError> {
        self.store.get_task(school_id, task_id).await
    }

    /// 首次取消返回 true；已结束或不存在任务返回 false。
    pub async fn cancel(&self, school_id: &SchoolId, task_id: &str) -> Result<bool, ItemError> {
        let first = self
            .store
            .request_cancel(school_id, task_id, self.now())
            .await?;
        if first {
            if let Some(flag) = self.cancels.lock().unwrap().get(task_id) {
                flag.store(true, Ordering::Relaxed);
            }
        }
        Ok(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use item_ports::{CoverageReport, ItemType};
    use std::time::Duration;

    /// 内存共享存储实现，用于测试队列语义（生产用 PgStore）。
    #[derive(Default)]
    struct MemoryTaskStore {
        tasks: Mutex<HashMap<(String, String), (PaperTask, bool)>>,
    }

    #[async_trait]
    impl PaperTaskStore for MemoryTaskStore {
        async fn create_task(&self, task: &PaperTask) -> Result<(), ItemError> {
            self.tasks.lock().unwrap().insert(
                (task.school_id.clone(), task.task_id.clone()),
                (task.clone(), false),
            );
            Ok(())
        }
        async fn update_task(
            &self,
            school_id: &SchoolId,
            task: &PaperTask,
        ) -> Result<(), ItemError> {
            let mut guard = self.tasks.lock().unwrap();
            if let Some((stored, cancelled)) =
                guard.get_mut(&(school_id.clone(), task.task_id.clone()))
            {
                if !matches!(
                    stored.status,
                    PaperTaskStatus::Pending | PaperTaskStatus::Running
                ) || *cancelled
                {
                    return Ok(());
                }
                *stored = task.clone();
            }
            Ok(())
        }
        async fn get_task(
            &self,
            school_id: &SchoolId,
            task_id: &str,
        ) -> Result<Option<PaperTask>, ItemError> {
            Ok(self
                .tasks
                .lock()
                .unwrap()
                .get(&(school_id.clone(), task_id.to_owned()))
                .map(|(t, _)| t.clone()))
        }
        async fn request_cancel(
            &self,
            school_id: &SchoolId,
            task_id: &str,
            now: DateTime<Utc>,
        ) -> Result<bool, ItemError> {
            let mut guard = self.tasks.lock().unwrap();
            if let Some((task, flag)) = guard.get_mut(&(school_id.clone(), task_id.to_owned())) {
                if matches!(task.status, PaperTaskStatus::Pending | PaperTaskStatus::Running) {
                    task.status = PaperTaskStatus::Cancelled;
                    task.progress = 0;
                    task.plan = None;
                    task.finished_at = Some(now);
                    *flag = true;
                    return Ok(true);
                }
            }
            Ok(false)
        }
        async fn is_cancel_requested(
            &self,
            school_id: &SchoolId,
            task_id: &str,
        ) -> Result<bool, ItemError> {
            Ok(self
                .tasks
                .lock()
                .unwrap()
                .get(&(school_id.clone(), task_id.to_owned()))
                .is_some_and(|(_, f)| *f))
        }
    }

    struct MockGenerator {
        steps: usize,
    }

    #[async_trait]
    impl GeneratePort for MockGenerator {
        async fn generate(
            &self,
            _actor: &Actor,
            _blueprint: &Blueprint,
            _locked: &[StableId],
            cancel: &(dyn Fn() -> bool + Send + Sync),
        ) -> Result<PaperPlan, ItemError> {
            for _ in 0..self.steps {
                tokio::time::sleep(Duration::from_millis(2)).await;
                if cancel() {
                    return Err(ItemError::Cancelled);
                }
            }
            Ok(PaperPlan {
                items: Vec::new(),
                coverage: CoverageReport::default(),
                seed: 7,
                fitness: 0.0,
            })
        }
    }

    fn blueprint() -> Blueprint {
        Blueprint {
            school_id: "school-1".to_owned(),
            repo_id: "math-g7".to_owned(),
            ref_name: "main".to_owned(),
            knowledge_quotas: vec![item_ports::KnowledgeQuota {
                path: "数学/圆".to_owned(),
                count: 1,
            }],
            difficulty_mix: item_ports::DifficultyMix {
                easy: 0,
                medium: 1,
                hard: 0,
            },
            type_quotas: vec![item_ports::TypeQuota {
                item_type: ItemType::Choice,
                count: 1,
            }],
            total_score: 10,
            max_minutes: 10,
            exclusions: Vec::new(),
            seed: 7,
        }
    }

    fn actor(school: &str) -> Actor {
        Actor::new(
            "teacher-1",
            drafftink_contracts::ActorRole::Teacher,
            drafftink_contracts::Scope::new(school),
        )
    }

    #[tokio::test]
    async fn task_completes_and_is_tenant_isolated() {
        let queue = PaperTaskQueue::new(
            Arc::new(MockGenerator { steps: 2 }),
            Arc::new(MemoryTaskStore::default()),
        );
        let submitted = queue
            .submit(&actor("school-1"), &blueprint(), Vec::new())
            .await
            .unwrap();
        assert_eq!(submitted.status, PaperTaskStatus::Pending);

        let mut final_task = submitted.clone();
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            final_task = queue
                .get(&"school-1".to_owned(), &submitted.task_id)
                .await
                .unwrap()
                .unwrap();
            if final_task.status == PaperTaskStatus::Completed {
                break;
            }
        }
        assert_eq!(final_task.status, PaperTaskStatus::Completed);
        assert_eq!(final_task.progress, 100);
        assert!(final_task.plan.is_some());
        assert!(final_task.finished_at.is_some());

        // 存储层按 school_id 过滤：跨校查询不可见（不泄露任务是否存在）。
        assert_eq!(
            queue.get(&"school-2".to_owned(), &submitted.task_id).await.unwrap(),
            None
        );
        assert_eq!(
            queue.get(&"school-1".to_owned(), "missing").await.unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn cancellation_clears_intermediate_state() {
        let queue = PaperTaskQueue::new(
            Arc::new(MockGenerator { steps: 100 }),
            Arc::new(MemoryTaskStore::default()),
        );
        let submitted = queue
            .submit(&actor("school-1"), &blueprint(), Vec::new())
            .await
            .unwrap();
        assert!(queue
            .cancel(&"school-1".to_owned(), &submitted.task_id)
            .await
            .unwrap());
        assert!(!queue
            .cancel(&"school-1".to_owned(), &submitted.task_id)
            .await
            .unwrap());

        tokio::time::sleep(Duration::from_millis(60)).await;
        let task = queue
            .get(&"school-1".to_owned(), &submitted.task_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(task.status, PaperTaskStatus::Cancelled);
        assert!(task.plan.is_none());
        assert!(queue
            .cancels
            .lock()
            .unwrap()
            .get(&submitted.task_id)
            .is_none());
    }

    #[tokio::test]
    async fn cross_instance_cancel_visible_via_shared_store() {
        let store = Arc::new(MemoryTaskStore::default());
        let instance_a = PaperTaskQueue::new(Arc::new(MockGenerator { steps: 100 }), store.clone());
        let instance_b = PaperTaskQueue::new(Arc::new(MockGenerator { steps: 2 }), store);
        let submitted = instance_a
            .submit(&actor("school-1"), &blueprint(), Vec::new())
            .await
            .unwrap();
        assert!(instance_b
            .get(&"school-1".to_owned(), &submitted.task_id)
            .await
            .unwrap()
            .is_some());
        assert!(instance_b
            .cancel(&"school-1".to_owned(), &submitted.task_id)
            .await
            .unwrap());
        tokio::time::sleep(Duration::from_millis(150)).await;
        let task = instance_a
            .get(&"school-1".to_owned(), &submitted.task_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(task.status, PaperTaskStatus::Cancelled);
        assert!(task.plan.is_none());
    }
}
