//! 异步组卷任务队列（内存实现）。
//! §4 取消语义：取消立即置位原子标志，worker 在下一检查点终止并清空 plan；
//! 任务 ID 由 IdGenerator 分配，状态按 school_id 隔离。
//! 生产环境多实例部署时需把本队列替换为共享存储实现，DTO 与 API 不变。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use drafftink_contracts::Actor;
use item_core::PaperService;
use item_ports::{
    Blueprint, Clock, IdGenerator, ItemError, PaperPlan, PaperTask, PaperTaskStatus, SchoolId,
    StableId,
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
    I: item_ports::IdGenerator + 'static,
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
    tasks: Arc<Mutex<HashMap<String, PaperTask>>>,
    cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    generator: Arc<G>,
    ids: Arc<UuidIds>,
    clock: Arc<SystemClock>,
}

impl<G> PaperTaskQueue<G>
where
    G: GeneratePort,
{
    pub fn new(generator: Arc<G>) -> Self {
        Self {
            tasks: Arc::new(Mutex::new(HashMap::new())),
            cancels: Arc::new(Mutex::new(HashMap::new())),
            generator,
            ids: Arc::new(UuidIds),
            clock: Arc::new(SystemClock),
        }
    }

    fn mutate<F: FnOnce(&mut PaperTask)>(
        tasks: &Mutex<HashMap<String, PaperTask>>,
        id: &str,
        f: F,
    ) {
        if let Some(task) = tasks.lock().unwrap().get_mut(id) {
            f(task);
        }
    }

    fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    /// 提交后立即返回 Pending 任务；实际求解在后台 tokio 任务中进行。
    pub fn submit(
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
        self.tasks
            .lock()
            .unwrap()
            .insert(task_id.clone(), task.clone());

        let flag = Arc::new(AtomicBool::new(false));
        self.cancels
            .lock()
            .unwrap()
            .insert(task_id.clone(), flag.clone());

        let tasks = self.tasks.clone();
        let cancels = self.cancels.clone();
        let generator = self.generator.clone();
        let actor = actor.clone();
        let blueprint = blueprint.clone();
        let running_id = task_id.clone();
        let worker_flag = flag.clone();
        let clock = self.clock.clone();

        tokio::spawn(async move {
            Self::mutate(&tasks, &running_id, |task| {
                task.status = PaperTaskStatus::Running;
                task.progress = 10;
            });
            let cancelled = {
                let worker_flag = worker_flag.clone();
                move || worker_flag.load(Ordering::Relaxed)
            };
            let result = generator
                .generate(&actor, &blueprint, &locked, &cancelled)
                .await;

            // 取消句柄一律清理，避免任务结束后残留中间状态。
            cancels.lock().unwrap().remove(&running_id);
            let finished_at = clock.now();
            Self::mutate(&tasks, &running_id, |task| {
                if flag.load(Ordering::Relaxed) || matches!(result, Err(ItemError::Cancelled)) {
                    task.status = PaperTaskStatus::Cancelled;
                    task.progress = 0;
                    task.plan = None;
                } else {
                    match result {
                        Ok(plan) => {
                            task.status = PaperTaskStatus::Completed;
                            task.progress = 100;
                            task.plan = Some(plan);
                        }
                        Err(err) => {
                            task.status = PaperTaskStatus::Failed;
                            task.error_code = Some(err.code().to_owned());
                        }
                    }
                }
                task.finished_at = Some(finished_at);
            });
        });

        Ok(task)
    }

    pub fn get(&self, school_id: &SchoolId, task_id: &str) -> Result<Option<PaperTask>, ItemError> {
        let tasks = self.tasks.lock().unwrap();
        let Some(task) = tasks.get(task_id) else {
            return Ok(None);
        };
        if task.school_id != *school_id {
            return Err(ItemError::ScopeDenied);
        }
        Ok(Some(task.clone()))
    }

    /// 首次取消返回 true；已结束或不存在任务返回 false。
    pub fn cancel(&self, school_id: &SchoolId, task_id: &str) -> Result<bool, ItemError> {
        let mut tasks = self.tasks.lock().unwrap();
        let Some(task) = tasks.get_mut(task_id) else {
            return Ok(false);
        };
        if task.school_id != *school_id {
            return Err(ItemError::ScopeDenied);
        }
        if !matches!(
            task.status,
            PaperTaskStatus::Pending | PaperTaskStatus::Running
        ) {
            return Ok(false);
        }
        task.status = PaperTaskStatus::Cancelled;
        task.progress = 0;
        task.plan = None;
        task.finished_at = Some(self.now());
        drop(tasks);

        if let Some(flag) = self.cancels.lock().unwrap().get(task_id) {
            flag.store(true, Ordering::Relaxed);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use item_ports::{CoverageReport, ItemType};
    use std::time::Duration;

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
        let queue = PaperTaskQueue::new(Arc::new(MockGenerator { steps: 2 }));
        let submitted = queue
            .submit(&actor("school-1"), &blueprint(), Vec::new())
            .unwrap();
        assert_eq!(submitted.status, PaperTaskStatus::Pending);

        let mut final_task = submitted.clone();
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            final_task = queue
                .get(&"school-1".to_owned(), &submitted.task_id)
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

        assert_eq!(
            queue.get(&"school-2".to_owned(), &submitted.task_id),
            Err(ItemError::ScopeDenied)
        );
        assert_eq!(queue.get(&"school-1".to_owned(), "missing").unwrap(), None);
    }

    #[tokio::test]
    async fn cancellation_clears_intermediate_state() {
        let queue = PaperTaskQueue::new(Arc::new(MockGenerator { steps: 100 }));
        let submitted = queue
            .submit(&actor("school-1"), &blueprint(), Vec::new())
            .unwrap();
        assert!(queue
            .cancel(&"school-1".to_owned(), &submitted.task_id)
            .unwrap());
        assert!(!queue
            .cancel(&"school-1".to_owned(), &submitted.task_id)
            .unwrap());

        // worker 终止后仍保持 Cancelled，且不残留 plan。
        tokio::time::sleep(Duration::from_millis(30)).await;
        let task = queue
            .get(&"school-1".to_owned(), &submitted.task_id)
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
}
