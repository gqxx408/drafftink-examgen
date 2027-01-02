//! axum 路由。四道闸门中服务端负责：验 token → RBAC + 数据域；
//! 存储层强制 school_id 条件；Tauri capability 属于客户端闸门，不在本服务。

use std::collections::BTreeMap;

use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Utc};
use drafftink_contracts::{Actor, ActorRole, EventEnvelope, EventKind, EventPayload};
use item_core::{
    ancestor_paths, evaluate_pair, evaluate_samples, normalize, reviewed_asset, subtree_paths,
    validate_tree, EvalSample,
};
use item_ports::{
    Blueprint, CandidateSource, CapabilityAudit, CapabilityAuditStore, CommitRecord, Difficulty, FormulaAssetRecord,
    FormulaAssetStore, FormulaReview, GitStore, ItemContent, ItemError, ItemQuery, ItemStatEntry,
    ItemStatRecord, ItemStatsStore, ItemType, KnowledgeNode, KnowledgeTreeStore, Page, PaperPlan,
    PaperRecord, PaperStore, PaperTask, RefineOp, Repo, RepoStore, SearchFilter, SearchHit,
    StableId,
};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    error::{ApiError, ApiResult},
    state::AppState,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SchoolQuery {
    school_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportQuery {
    school_id: String,
    /// `snapshot` 返回错题本可离线消费的试卷快照（JSON）；默认 ODT。
    #[serde(default)]
    format: Option<String>,
    /// ODT 版次：`student`（默认，不含答案）或 `teacher`（含答案与解析）。
    #[serde(default)]
    edition: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitQuery {
    school_id: String,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    50
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateRepoBody {
    school_id: String,
    repo_id: String,
    name: String,
    #[serde(default = "default_branch")]
    default_branch: String,
}

fn default_branch() -> String {
    "main".to_owned()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangeBody {
    stable_id: StableId,
    content: Option<ItemContent>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitBody {
    school_id: String,
    branch: String,
    message: String,
    changes: Vec<ChangeBody>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BranchBody {
    school_id: String,
    name: String,
    from_ref: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TagBody {
    school_id: String,
    name: String,
    commit_hash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RevertBody {
    school_id: String,
    branch: String,
    commit_hash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MergeRequestBody {
    school_id: String,
    source_ref: String,
    target_ref: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MergeBody {
    school_id: String,
    #[serde(default)]
    resolutions: BTreeMap<StableId, BTreeMap<String, Value>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GenerateBody {
    blueprint: Blueprint,
    #[serde(default)]
    locked: Vec<StableId>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NormalizeBody {
    latex: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefineBody {
    blueprint: Blueprint,
    plan: PaperPlan,
    op: RefineOp,
}

/// 网关聚合用：不注册 `/health`（由网关统一提供）。
pub fn router_no_health(state: AppState) -> Router {
    router_inner(state, false)
}

pub fn router(state: AppState) -> Router {
    router_inner(state, true)
}

fn router_inner(state: AppState, include_health: bool) -> Router {
    let mut r = Router::new()
        .route("/api/repos", get(list_repos).post(create_repo))
        .route("/api/repos/{repo_id}/items", get(list_items).post(create_item))
        .route("/api/repos/{repo_id}/items/import", post(import_items))
        .route("/api/repos/{repo_id}/candidates", get(candidate_stats))
        .route("/api/items/{stable_id}", get(get_item_detail))
        .route(
            "/api/repos/{repo_id}/commits",
            get(list_commits).post(create_commit),
        )
        .route("/api/repos/{repo_id}/branches", post(create_branch))
        .route("/api/repos/{repo_id}/tags", post(create_tag))
        .route("/api/repos/{repo_id}/revert", post(revert_commit))
        .route("/api/repos/{repo_id}/merge-requests", post(open_mr))
        .route("/api/mr/{mr_id}/merge", post(merge_mr))
        .route("/api/papers/generate", post(generate_paper))
        .route("/api/papers/preview", post(preview_paper))
        .route("/api/papers/diagnose", post(diagnose_paper))
        .route("/api/papers/refine", post(refine_paper))
        .route("/api/papers/tasks/{task_id}", get(get_paper_task))
        .route(
            "/api/papers/tasks/{task_id}/cancel",
            post(cancel_paper_task),
        )
        .route("/api/papers", post(publish_paper))
        .route("/api/papers/by-ref", get(get_paper_by_ref))
        .route("/api/papers/{paper_id}/export", post(export_paper))
        .route("/api/capabilities", post(issue_paper_capability))
        .route("/api/formula/normalize", post(normalize_formula))
        .route("/api/formula/evaluate", post(evaluate_formula))
        .route("/api/formula/assets", get(list_formula_assets).post(create_formula_asset))
        .route("/api/formula/slots", post(detect_formula_slots))
        .route("/api/formula/assets/{asset_id}", get(get_formula_asset))
        .route("/api/events/outbox", get(list_outbox))
        .route("/api/events/ack", post(ack_event))
        .route("/api/audit", get(list_audit))
        .route("/api/reviews/{operation_id}/decide", post(decide_review))
        .route("/api/reviews/{operation_id}/status", get(review_status))
        .route("/api/items/{stable_id}/l3", post(store_l3_secret))
        .route("/api/item-stats", get(list_item_stats))
        .route("/api/item-stats/ingest", post(ingest_item_stats))
        .route("/api/stats/export", get(export_stats_ods))
        .route(
            "/api/knowledge/tree",
            get(list_knowledge_tree).post(put_knowledge_node),
        )
        .route("/api/knowledge/subtree", get(list_knowledge_subtree))
        .route("/api/knowledge/ancestors", get(list_knowledge_ancestors));
    if include_health {
        r = r.route("/health", get(health));
    }
    r.with_state(state)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemStatsIngestBody {
    /// 契约事件信封：event_id 为幂等键，payload 须为 grade.updated。
    envelope: EventEnvelope,
    stats: Vec<ItemStatEntry>,
}

/// POST /api/item-stats/ingest —— 回流逐题统计，按 `event_id` 幂等写 `item_stats`。
///
/// 口径：事件只声明来源与学校，统计明细随同步投递携带（与 P1 事件入口同模式），
/// 存储层以 `(school_id, event_id)` 去重保证重放不重复累加 `used_count`。
async fn ingest_item_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ItemStatsIngestBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    if body.envelope.kind() != EventKind::GradeUpdated {
        return Err(ApiError(ItemError::InvalidArgument));
    }
    body.envelope
        .validate()
        .map_err(|_| ApiError(ItemError::InvalidArgument))?;
    let EventPayload::GradeUpdated { school_id, .. } = &body.envelope.payload else {
        return Err(ApiError(ItemError::InvalidArgument));
    };
    require_school(&actor, school_id)?;
    if body.stats.is_empty() || body.stats.len() > 2000 {
        return Err(ApiError(ItemError::InvalidArgument));
    }
    let first_applied = state
        .store
        .upsert_item_stats(school_id, &body.envelope.event_id, &body.stats)
        .await?;
    Ok(Json(serde_json::json!({
        "eventId": body.envelope.event_id,
        "firstApplied": first_applied,
        "count": body.stats.len(),
    })))
}

/// GET /api/item-stats?schoolId=... —— 读取已回写的统计与派生质量分。
async fn list_item_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SchoolQuery>,
) -> ApiResult<Json<Vec<ItemStatRecord>>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    Ok(Json(state.store.list_item_stats(&query.school_id).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatsExportQuery {
    school_id: String,
    repo_id: String,
}

/// GET /api/stats/export?schoolId=&repoId= —— 基于真实 item_stats + 知识点树 +
/// 题库检索结果，产品侧直出 .ods 多 sheet（item_stat / knowledge_mastery / summary）。
/// 逐题作答明细属 L3 学生数据，不在本服务，因此不伪造 S-P 表。
async fn export_stats_ods(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<StatsExportQuery>,
) -> ApiResult<Response> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    let stats = state.store.list_item_stats(&query.school_id).await?;
    let nodes = state.store.list_nodes(&query.school_id).await?;
    let hits = state
        .store
        .search(
            &query.school_id,
            &query.repo_id,
            &SearchFilter { limit: 2000, ..Default::default() },
        )
        .await?
        .items;

    use item_export::{OdsCell, OdsSheet};
    let hit_by_id: BTreeMap<&str, &SearchHit> =
        hits.iter().map(|h| (h.stable_id.as_str(), h)).collect();

    // sheet 1: 逐题 CTT 统计（仅回流过的题）
    let mut stat_rows = Vec::new();
    for s in &stats {
        let kps = hit_by_id
            .get(s.stable_id.as_str())
            .map(|h| h.knowledge_points.join(" / "))
            .unwrap_or_default();
        stat_rows.push(vec![
            OdsCell::Text(s.stable_id.clone()),
            OdsCell::Percent(s.correct_rate),
            OdsCell::Number(s.discrimination),
            OdsCell::Number(s.quality_score),
            OdsCell::Number(s.used_count as f64),
            OdsCell::Number(s.minutes as f64),
            OdsCell::Text(kps),
        ]);
    }

    // sheet 2: 知识点达成率（由该知识点下已回流题目的 p / D 均值计算）
    let mut mastery_rows = Vec::new();
    for node in &nodes {
        let matched: Vec<&ItemStatRecord> = stats
            .iter()
            .filter(|s| {
                hit_by_id
                    .get(s.stable_id.as_str())
                    .is_some_and(|h| {
                        h.knowledge_points.iter().any(|p| {
                            p == &node.path || p.starts_with(&format!("{}/", node.path))
                        })
                    })
            })
            .collect();
        let n = matched.len();
        let mean_p = if n == 0 { 0.0 } else { matched.iter().map(|s| s.correct_rate).sum::<f64>() / n as f64 };
        let mean_d = if n == 0 { 0.0 } else { matched.iter().map(|s| s.discrimination).sum::<f64>() / n as f64 };
        mastery_rows.push(vec![
            OdsCell::Text(node.path.clone()),
            OdsCell::Text(node.label.clone()),
            OdsCell::Number(n as f64),
            OdsCell::Percent(mean_p),
            OdsCell::Number(mean_d),
        ]);
    }

    // sheet 3: 汇总（注明 S-P 表依赖的作答明细不在本服务）
    let mean_p = if stats.is_empty() { 0.0 } else { stats.iter().map(|s| s.correct_rate).sum::<f64>() / stats.len() as f64 };
    let mean_d = if stats.is_empty() { 0.0 } else { stats.iter().map(|s| s.discrimination).sum::<f64>() / stats.len() as f64 };
    let summary_rows = vec![
        vec![OdsCell::Text("schoolId".into()), OdsCell::Text(query.school_id.clone())],
        vec![OdsCell::Text("repoId".into()), OdsCell::Text(query.repo_id.clone())],
        vec![OdsCell::Text("题库题目数".into()), OdsCell::Number(hits.len() as f64)],
        vec![OdsCell::Text("回流统计题数".into()), OdsCell::Number(stats.len() as f64)],
        vec![OdsCell::Text("知识点节点数".into()), OdsCell::Number(nodes.len() as f64)],
        vec![OdsCell::Text("平均正确率 P".into()), OdsCell::Percent(mean_p)],
        vec![OdsCell::Text("平均区分度 D".into()), OdsCell::Number(mean_d)],
        vec![OdsCell::Text("S-P 表说明".into()), OdsCell::Text("逐题作答明细属 L3 学生数据，不进本服务；S-P 表需由阅卷侧生成".into())],
    ];
    let sheets = vec![
        OdsSheet {
            name: "item_stat".into(),
            headers: vec!["stableId".into(), "P".into(), "D".into(), "qualityScore".into(), "usedCount".into(), "minutes".into(), "knowledgePoints".into()],
            rows: stat_rows,
        },
        OdsSheet {
            name: "knowledge_mastery".into(),
            headers: vec!["path".into(), "label".into(), "statsCount".into(), "meanP".into(), "meanD".into()],
            rows: mastery_rows,
        },
        OdsSheet {
            name: "summary".into(),
            headers: vec!["key".into(), "value".into()],
            rows: summary_rows,
        },
    ];
    let doc = item_export::export_ods(&sheets, &query.school_id)
        .map_err(|_| ApiError(ItemError::Internal))?;
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/vnd.oasis.opendocument.spreadsheet")
        .header("content-disposition", format!("attachment; filename=\"stats-{}.ods\"", query.repo_id))
        .header("x-doc-hash", doc.doc_hash)
        .body(Body::from(doc.ods))
        .map_err(|_| ApiError(ItemError::Internal))
}

async fn health() -> Json<Value> {
    Json(serde_json::json!({
        "status": "ok",
        "service": "sharing",
        "schemaVersion": 1,
    }))
}

fn bearer(headers: &HeaderMap) -> ApiResult<&str> {
    headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim)
        .ok_or(ItemError::Unauthorized.into())
}

async fn authenticate(state: &AppState, headers: &HeaderMap) -> ApiResult<Actor> {
    Ok(state.auth.verify_access(bearer(headers)?).await?)
}

fn require_write(actor: &Actor) -> ApiResult<()> {
    let allowed = matches!(
        actor.role,
        ActorRole::Teacher
            | ActorRole::ClassTeacher
            | ActorRole::Dean
            | ActorRole::SchoolAdmin
            | ActorRole::AssetAdmin
    );
    if !allowed {
        return Err(ApiError(ItemError::ScopeDenied));
    }
    Ok(())
}

fn require_school(actor: &Actor, school_id: &str) -> ApiResult<()> {
    if !actor.scope.allows_school(school_id) {
        return Err(ApiError(ItemError::ScopeDenied));
    }
    Ok(())
}

async fn list_repos(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SchoolQuery>,
) -> ApiResult<Json<Vec<Repo>>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    Ok(Json(state.store.list_repos(&query.school_id).await?))
}

async fn create_repo(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateRepoBody>,
) -> ApiResult<Json<Repo>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    let repo = Repo {
        repo_id: body.repo_id,
        school_id: body.school_id,
        name: body.name,
        default_branch: body.default_branch,
    };
    state.items.create_repo(&actor, &repo).await?;
    Ok(Json(repo))
}

async fn list_commits(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repo_id): Path<String>,
    Query(query): Query<CommitQuery>,
) -> ApiResult<Json<Vec<CommitRecord>>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    Ok(Json(
        state
            .store
            .list_commits(&query.school_id, &repo_id, query.limit)
            .await?,
    ))
}

async fn create_commit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repo_id): Path<String>,
    Json(body): Json<CommitBody>,
) -> ApiResult<Json<CommitRecord>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    let changes = body
        .changes
        .into_iter()
        .map(|change| (change.stable_id, change.content))
        .collect::<Vec<_>>();
    let commit = state
        .items
        .commit(
            &actor,
            &body.school_id,
            &repo_id,
            &body.branch,
            &body.message,
            &changes,
        )
        .await?;
    Ok(Json(commit))
}

async fn create_branch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repo_id): Path<String>,
    Json(body): Json<BranchBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    let reference = state
        .items
        .create_branch(
            &actor,
            &body.school_id,
            &repo_id,
            &body.name,
            &body.from_ref,
        )
        .await?;
    Ok(Json(
        serde_json::json!({ "name": reference.name, "targetHash": reference.target_hash }),
    ))
}

async fn create_tag(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repo_id): Path<String>,
    Json(body): Json<TagBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    let reference = state
        .items
        .tag(
            &actor,
            &body.school_id,
            &repo_id,
            &body.name,
            &body.commit_hash,
        )
        .await?;
    Ok(Json(
        serde_json::json!({ "name": reference.name, "targetHash": reference.target_hash }),
    ))
}

async fn revert_commit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repo_id): Path<String>,
    Json(body): Json<RevertBody>,
) -> ApiResult<Json<CommitRecord>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    Ok(Json(
        state
            .items
            .revert(
                &actor,
                &body.school_id,
                &repo_id,
                &body.branch,
                &body.commit_hash,
            )
            .await?,
    ))
}

async fn open_mr(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repo_id): Path<String>,
    Json(body): Json<MergeRequestBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    let mr = state
        .items
        .open_merge_request(
            &actor,
            &body.school_id,
            &repo_id,
            &body.source_ref,
            &body.target_ref,
        )
        .await?;
    Ok(Json(serde_json::json!({
        "mrId": mr.mr_id,
        "status": mr.status,
        "baseHash": mr.base_hash,
    })))
}

async fn merge_mr(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(mr_id): Path<String>,
    Json(body): Json<MergeBody>,
) -> ApiResult<Json<CommitRecord>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    Ok(Json(
        state
            .items
            .merge_mr(&actor, &body.school_id, &mr_id, &body.resolutions)
            .await?,
    ))
}

async fn generate_paper(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<GenerateBody>,
) -> ApiResult<Json<PaperTask>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &body.blueprint.school_id)?;
    // 提交后立即返回任务 ID；客户端按 §4 语义轮询并可取消。
    let task = state
        .tasks
        .submit(&actor, &body.blueprint, body.locked)
        .await?;
    Ok(Json(task))
}

async fn get_paper_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Query(query): Query<SchoolQuery>,
) -> ApiResult<Json<PaperTask>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    state
        .tasks
        .get(&query.school_id, &task_id)
        .await?
        .ok_or(ApiError(ItemError::NotFound))
        .map(Json)
}

async fn cancel_paper_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<SchoolQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &body.school_id)?;
    let first_cancel = state.tasks.cancel(&body.school_id, &task_id).await?;
    Ok(Json(serde_json::json!({
        "taskId": task_id,
        "firstCancel": first_cancel,
    })))
}

async fn refine_paper(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RefineBody>,
) -> ApiResult<Json<PaperPlan>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &body.blueprint.school_id)?;
    Ok(Json(
        state
            .papers
            .refine(&actor, &body.blueprint, &body.plan, &body.op)
            .await?,
    ))
}

async fn normalize_formula(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<NormalizeBody>,
) -> ApiResult<Json<Value>> {
    authenticate(&state, &headers).await?;
    Ok(Json(serde_json::json!({ "latex": normalize(&body.latex) })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemListQuery {
    school_id: String,
    keyword: Option<String>,
    knowledge_path: Option<String>,
    difficulty: Option<Difficulty>,
    item_type: Option<ItemType>,
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PublishBody {
    school_id: String,
    blueprint: Blueprint,
    plan: PaperPlan,
    commit_hash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PaperRefQuery {
    paper_id: String,
    commit: String,
    sid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CapabilityBody {
    school_id: String,
    paper_id: String,
    #[serde(default = "default_audience")]
    audience: String,
    #[serde(default = "default_permission")]
    permission: String,
    ttl_seconds: Option<i64>,
}

fn default_audience() -> String {
    "sharing".to_owned()
}

fn default_permission() -> String {
    "viewer".to_owned()
}

async fn list_items(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repo_id): Path<String>,
    Query(query): Query<ItemListQuery>,
) -> ApiResult<Json<Page<SearchHit>>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    let filter = SearchFilter {
        keyword: query.keyword.unwrap_or_default(),
        knowledge_path: query.knowledge_path,
        difficulty: query.difficulty,
        item_type: query.item_type,
        offset: query.offset.unwrap_or(0),
        limit: query.limit.unwrap_or(20),
    };
    Ok(Json(
        state
            .store
            .search(&query.school_id, &repo_id, &filter)
            .await?,
    ))
}

async fn publish_paper(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PublishBody>,
) -> ApiResult<Json<PaperRecord>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    let paper = state
        .papers
        .publish(&actor, &body.blueprint, &body.plan, &body.commit_hash)
        .await?;
    state
        .events
        .publish(
            &actor,
            &body.school_id,
            EventPayload::PaperPublished {
                school_id: body.school_id.clone(),
                paper_id: paper.paper_id.clone(),
                commit: paper.commit_hash.clone(),
                doc_hash: Some(paper.doc_hash.clone()),
            },
            Vec::new(),
        )
        .await?;
    state
        .audit
        .record(
            &actor,
            &body.school_id,
            "paper.publish",
            &paper.paper_id,
            &serde_json::json!({ "docHash": paper.doc_hash }),
        )
        .await?;
    Ok(Json(paper))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CandidateQuery {
    school_id: String,
    #[serde(default = "default_branch_name")]
    ref_name: String,
}

fn default_branch_name() -> String {
    "main".to_owned()
}

/// GET /api/repos/{repo_id}/candidates —— 候选池统计（按知识点/难度/题型），
/// 与求解器使用同一 CandidateSource 口径，供组卷前评估题量是否充足。
async fn candidate_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repo_id): Path<String>,
    Query(query): Query<CandidateQuery>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    let candidates = state
        .store
        .collect_candidates(&query.school_id, &repo_id, &query.ref_name)
        .await?;
    let mut by_knowledge: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_difficulty: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
    for c in &candidates {
        for path in &c.content.knowledge_points {
            *by_knowledge.entry(path.clone()).or_default() += 1;
        }
        let diff = serde_json::to_value(c.content.difficulty)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        let itype = serde_json::to_value(c.content.item_type)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        *by_difficulty.entry(diff).or_default() += 1;
        *by_type.entry(itype).or_default() += 1;
    }
    Ok(Json(serde_json::json!({
        "total": candidates.len(),
        "refName": query.ref_name,
        "byKnowledge": by_knowledge,
        "byDifficulty": by_difficulty,
        "byType": by_type,
    })))
}

/// POST /api/papers/diagnose —— 蓝图缺口诊断（具体知识点候选不足原因）。
async fn diagnose_paper(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Blueprint>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &body.school_id)?;
    let reasons = state.papers.diagnose(&actor, &body).await?;
    Ok(Json(serde_json::json!({ "reasons": reasons })))
}

/// POST /api/papers/preview —— 发布前按 plan 解析完整卷面题目，不写库。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewPaperBody {
    blueprint: Blueprint,
    plan: PaperPlan,
}

async fn preview_paper(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PreviewPaperBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &body.blueprint.school_id)?;
    let questions = state
        .papers
        .preview(&actor, &body.blueprint, &body.plan)
        .await?;
    Ok(Json(serde_json::json!({
        "questions": questions,
        "plan": body.plan,
    })))
}

async fn export_paper(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(paper_id): Path<String>,
    Query(query): Query<ExportQuery>,
) -> ApiResult<Response> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    let paper = state
        .store
        .get_paper(&query.school_id, &paper_id)
        .await?
        .ok_or(ItemError::NotFound)?;
    if query.format.as_deref() == Some("snapshot") {
        let snap = state.papers.export_snapshot(&paper)?;
        let bytes = serde_json::to_vec(&snap).map_err(|_| ApiError(ItemError::Internal))?;
        return Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "application/json")
            .header(
                "content-disposition",
                format!("attachment; filename=\"{paper_id}.snapshot.json\""),
            )
            .header("x-doc-hash", paper.doc_hash)
            .header("x-sid", paper.sid)
            .body(Body::from(bytes))
            .map_err(|_| ApiError(ItemError::Internal));
    }
    let edition = match query.edition.as_deref().unwrap_or("student") {
        "student" => item_export::PaperEdition::Student,
        "teacher" => item_export::PaperEdition::Teacher,
        _ => return Err(ApiError(ItemError::InvalidArgument)),
    };
    let doc = state.papers.export_with_edition(&paper, edition)?;
    let filename = match edition {
        item_export::PaperEdition::Student => format!("{paper_id}.odt"),
        item_export::PaperEdition::Teacher => format!("{paper_id}-teacher.odt"),
    };
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/vnd.oasis.opendocument.text")
        .header("x-edition", match edition {
            item_export::PaperEdition::Student => "student",
            item_export::PaperEdition::Teacher => "teacher",
        })
        .header("content-disposition", format!("attachment; filename=\"{filename}\""))
        .header("x-doc-hash", doc.doc_hash)
        .header("x-sid", paper.sid)
        .body(Body::from(doc.odt))
        .map_err(|_| ApiError(ItemError::Internal))
}

/// 试卷卡深链：只接受能力卡券（不是 access token），先验签/受众/资源/撤销，再按引用取内容。
async fn get_paper_by_ref(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PaperRefQuery>,
) -> ApiResult<Json<Value>> {
    let claims = state
        .auth
        .verify_capability(bearer(&headers)?, "sharing", Some(&query.paper_id))
        .await?;
    if state.revocations.is_revoked(&claims.jti).await? {
        return Err(ApiError(ItemError::CapabilityExpired));
    }
    let school_id = claims.scope.school_id.clone();
    let paper = state
        .store
        .get_by_ref(&school_id, &query.paper_id, &query.commit, &query.sid)
        .await?
        .ok_or(ItemError::NotFound)?;
    let payload = serde_json::to_value(paper).map_err(|_| ApiError(ItemError::Internal))?;
    Ok(Json(payload))
}

/// 代理 drafftink-id 签发卡券；撤销状态仍由身份源维护，本地只留签发审计。
async fn issue_paper_capability(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CapabilityBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    let caller_token = bearer(&headers)?;
    state
        .store
        .get_paper(&body.school_id, &body.paper_id)
        .await?
        .ok_or(ItemError::NotFound)?;

    let request = serde_json::json!({
        "audience": body.audience,
        "permission": body.permission,
        "resource": body.paper_id,
        "ttlSeconds": body.ttl_seconds,
    });
    let response = state
        .id_issuer
        .issue_capability(caller_token, &request)
        .await?;
    let token = response
        .get("capabilityToken")
        .and_then(Value::as_str)
        .ok_or(ItemError::Internal)?
        .to_owned();
    let claims = response.get("claims").cloned().ok_or(ItemError::Internal)?;
    let jti = claims
        .get("jti")
        .and_then(Value::as_str)
        .ok_or(ItemError::Internal)?
        .to_owned();
    let expires_at = claims
        .get("exp")
        .and_then(Value::as_str)
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .map(|value| value.with_timezone(&Utc))
        .ok_or(ItemError::Internal)?;

    state
        .store
        .record_issue(&CapabilityAudit {
            jti: jti.clone(),
            school_id: body.school_id.clone(),
            paper_id: body.paper_id.clone(),
            actor: actor.id.clone(),
            audience: body.audience.clone(),
            expires_at,
            created_at: Utc::now(),
            revoked_at: None,
        })
        .await?;
    Ok(Json(serde_json::json!({
        "capabilityToken": token,
        "jti": jti,
        "paperId": body.paper_id,
        "audience": body.audience,
        "expiresAt": expires_at,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FormulaEvaluateBody {
    expected_latex: Option<String>,
    predicted_latex: Option<String>,
    samples: Option<Vec<EvalSample>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FormulaAssetBody {
    school_id: String,
    review: FormulaReview,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventQuery {
    school_id: String,
    #[serde(default)]
    after: i64,
    #[serde(default = "default_limit")]
    limit: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AckBody {
    school_id: String,
    event_id: String,
}

/// 三档判定：单对公式直接返回档位；传 samples 时返回评测汇总与基线偏差。
async fn evaluate_formula(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FormulaEvaluateBody>,
) -> ApiResult<Json<Value>> {
    authenticate(&state, &headers).await?;
    if let Some(samples) = body.samples {
        let summary = evaluate_samples(&samples);
        let check = item_core::compare_with_baseline(&summary);
        return Ok(Json(serde_json::json!({
            "summary": summary,
            "baseline": item_core::PUBLISHED_BASELINE,
            "check": check,
        })));
    }
    let expected = body.expected_latex.ok_or(ItemError::InvalidArgument)?;
    let predicted = body.predicted_latex.ok_or(ItemError::InvalidArgument)?;
    Ok(Json(
        serde_json::to_value(evaluate_pair(&expected, &predicted))
            .map_err(|_| ApiError(ItemError::Internal))?,
    ))
}

async fn create_formula_asset(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FormulaAssetBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    // 审核人与内容哈希由服务端按当前身份与规范化内容生成，绝不信任前端占位值。
    let mut review = body.review;
    review.reviewed_by = actor.id.clone();
    let normalized = item_core::normalize(&review.latex);
    review.content_hash = item_domain::content_hash(&serde_json::json!({
        "latex": normalized,
        "assetId": review.asset_id,
        "sourceMistakeId": review.source_mistake_id,
    }));
    // 未校对 / 含 OCR 占位的资产在这里被拒绝，存储层还有 CHECK 约束兜底。
    let asset = reviewed_asset(&review)?;
    state
        .store
        .put_reviewed(&FormulaAssetRecord {
            school_id: body.school_id.clone(),
            asset: asset.clone(),
            reviewed_at: Utc::now(),
        })
        .await?;
    state
        .events
        .publish(
            &actor,
            &body.school_id,
            EventPayload::FormulaExported {
                school_id: body.school_id.clone(),
                asset_id: asset.asset_id.clone(),
                content_hash: asset.content_hash.clone(),
                reviewed_by: asset.reviewed_by.clone(),
            },
            Vec::new(),
        )
        .await?;
    Ok(Json(
        serde_json::to_value(asset).map_err(|_| ApiError(ItemError::Internal))?,
    ))
}

/// GET /api/formula/assets?schoolId=... —— 已人工校对入库的 FormulaAsset 列表。
async fn list_formula_assets(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SchoolQuery>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    let records = state.store.list_reviewed(&query.school_id).await?;
    let assets: Vec<Value> = records
        .into_iter()
        .map(|r| serde_json::json!({
            "assetId": r.asset.asset_id,
            "latex": r.asset.latex,
            "svg": r.asset.svg,
            "sourceMistakeId": r.asset.source_mistake_id,
            "reviewedBy": r.asset.reviewed_by,
            "contentHash": r.asset.content_hash,
            "reviewedAt": r.reviewed_at,
        }))
        .collect();
    Ok(Json(serde_json::json!(assets)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FormulaSlotsBody {
    text: String,
    source_image_ref: String,
}

/// POST /api/formula/slots —— OCR 草稿定位 `$$?$$` 占位槽，不猜 LaTeX、不入库。
async fn detect_formula_slots(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FormulaSlotsBody>,
) -> ApiResult<Json<Value>> {
    let _actor = authenticate(&state, &headers).await?;
    if body.source_image_ref.trim().is_empty() {
        return Err(ApiError(ItemError::InvalidArgument));
    }
    let slots = item_core::find_formula_slots(&body.text, &body.source_image_ref);
    Ok(Json(serde_json::json!(slots)))
}

async fn get_formula_asset(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(asset_id): Path<String>,
    Query(query): Query<SchoolQuery>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    let record = state
        .store
        .get_reviewed(&query.school_id, &asset_id)
        .await?
        .ok_or(ItemError::NotFound)?;
    Ok(Json(
        serde_json::to_value(record.asset).map_err(|_| ApiError(ItemError::Internal))?,
    ))
}

async fn list_outbox(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<EventQuery>,
) -> ApiResult<Json<Vec<item_ports::OutboxEvent>>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    Ok(Json(
        state
            .events
            .list_pending(&query.school_id, query.after, query.limit)
            .await?,
    ))
}

async fn ack_event(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AckBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &body.school_id)?;
    let first_ack = state.events.ack(&body.school_id, &body.event_id).await?;
    Ok(Json(serde_json::json!({
        "eventId": body.event_id,
        "firstAck": first_ack,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuditQuery {
    school_id: String,
    after: Option<String>,
    #[serde(default = "default_limit")]
    limit: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewDecideBody {
    school_id: String,
    approved: bool,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct L3WriteBody {
    school_id: String,
    operation_id: String,
    /// 明文只在内存中存在；写库前由 L3Service 加密，审计只记哈希。
    value: Value,
}

fn require_sensitive_role(actor: &Actor) -> ApiResult<()> {
    if !matches!(actor.role, ActorRole::Dean | ActorRole::SchoolAdmin) {
        return Err(ApiError(ItemError::ScopeDenied));
    }
    Ok(())
}

async fn list_audit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_sensitive_role(&actor)?;
    require_school(&actor, &query.school_id)?;
    let records = state
        .audit
        .list(&query.school_id, query.after.as_deref(), query.limit)
        .await?;
    Ok(Json(
        serde_json::to_value(records).map_err(|_| ApiError(ItemError::Internal))?,
    ))
}

async fn decide_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(operation_id): Path<String>,
    Json(body): Json<ReviewDecideBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_sensitive_role(&actor)?;
    require_school(&actor, &body.school_id)?;
    let status = state
        .review
        .decide(
            &actor,
            &body.school_id,
            &operation_id,
            body.approved,
            &body.reason,
        )
        .await?;
    Ok(Json(serde_json::json!({
        "operationId": operation_id,
        "status": format!("{status:?}"),
    })))
}

async fn review_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(operation_id): Path<String>,
    Query(query): Query<SchoolQuery>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_sensitive_role(&actor)?;
    require_school(&actor, &query.school_id)?;
    let status = state.review.status(&query.school_id, &operation_id).await?;
    Ok(Json(serde_json::json!({
        "operationId": operation_id,
        "status": format!("{status:?}"),
    })))
}

/// L3 写入必须双人复核通过；明文不经审计、不经事件。
async fn store_l3_secret(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(stable_id): Path<String>,
    Json(body): Json<L3WriteBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_sensitive_role(&actor)?;
    require_school(&actor, &body.school_id)?;
    state
        .review
        .require_ready(&body.school_id, &body.operation_id)
        .await?;
    state
        .l3
        .store_secret(&body.school_id, &stable_id, &body.value)
        .await?;
    state
        .audit
        .record(
            &actor,
            &body.school_id,
            "l3.write",
            &stable_id,
            &serde_json::json!({ "operationId": body.operation_id }),
        )
        .await?;
    Ok(Json(
        serde_json::json!({ "stored": true, "stableId": stable_id }),
    ))
}

async fn list_knowledge_tree(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SchoolQuery>,
) -> ApiResult<Json<Vec<KnowledgeNode>>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    Ok(Json(state.store.list_nodes(&query.school_id).await?))
}

/// 写入节点前整树校验；任何环 / 重名 / 跨校 parent 都拒绝。
async fn put_knowledge_node(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(node): Json<KnowledgeNode>,
) -> ApiResult<Json<KnowledgeNode>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &node.school_id)?;
    let mut nodes = state.store.list_nodes(&node.school_id).await?;
    nodes.retain(|existing| existing.node_id != node.node_id);
    nodes.push(node.clone());
    validate_tree(&nodes)?;
    state.store.put_node(&node).await?;
    state
        .audit
        .record(
            &actor,
            &node.school_id,
            "knowledge_node.write",
            &node.node_id,
            &serde_json::json!({ "path": node.path }),
        )
        .await?;
    Ok(Json(node))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KnowledgePathQuery {
    school_id: String,
    path: String,
}

async fn list_knowledge_subtree(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<KnowledgePathQuery>,
) -> ApiResult<Json<Vec<String>>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    let nodes = state.store.list_nodes(&query.school_id).await?;
    Ok(Json(subtree_paths(&nodes, &query.path)))
}

async fn list_knowledge_ancestors(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<KnowledgePathQuery>,
) -> ApiResult<Json<Vec<String>>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    Ok(Json(ancestor_paths(&query.path)))
}

// ------------------------------------------------------------ 录题闭环

/// 单题新增/编辑请求。省略 stable_id 时由 core 的 IdGenerator 生成。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PutItemBody {
    school_id: String,
    branch: String,
    stable_id: Option<StableId>,
    content: ItemContent,
    message: Option<String>,
}

/// POST /api/repos/{repo_id}/items —— 录题/改题的便捷入口。
/// 复用 ItemService::commit，保证内容寻址、Canonical JSON、Git 对象层与版本历史口径不变。
async fn create_item(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repo_id): Path<String>,
    Json(body): Json<PutItemBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    if body.branch.trim().is_empty() || body.content.stem.trim().is_empty() {
        return Err(ApiError(ItemError::InvalidArgument));
    }
    let stable_id = body
        .stable_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| state.items.new_stable_id());
    let message = body.message.unwrap_or_else(|| format!("录题：{}", stable_id));
    let changes = vec![(stable_id.clone(), Some(body.content.clone()))];
    let commit = state
        .items
        .commit(
            &actor,
            &body.school_id,
            &repo_id,
            &body.branch,
            &message,
            &changes,
        )
        .await?;
    Ok(Json(serde_json::json!({
        "stableId": stable_id,
        "repoId": repo_id,
        "branch": body.branch,
        "content": body.content,
        "commitHash": commit.hash,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportItemEntry {
    stable_id: Option<StableId>,
    content: ItemContent,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportItemsBody {
    school_id: String,
    branch: String,
    message: Option<String>,
    items: Vec<ImportItemEntry>,
}

/// POST /api/repos/{repo_id}/items/import —— 批量录题，单次 commit 写入（上限 500 题）。
async fn import_items(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repo_id): Path<String>,
    Json(body): Json<ImportItemsBody>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_write(&actor)?;
    require_school(&actor, &body.school_id)?;
    if body.branch.trim().is_empty() || body.items.is_empty() || body.items.len() > 500 {
        return Err(ApiError(ItemError::InvalidArgument));
    }
    let mut changes = Vec::with_capacity(body.items.len());
    let mut ids = Vec::with_capacity(body.items.len());
    for entry in body.items {
        if entry.content.stem.trim().is_empty() {
            return Err(ApiError(ItemError::InvalidArgument));
        }
        let id = entry
            .stable_id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| state.items.new_stable_id());
        ids.push(id.clone());
        changes.push((id, Some(entry.content)));
    }
    let message = body
        .message
        .unwrap_or_else(|| format!("批量录题：{} 题", ids.len()));
    let commit = state
        .items
        .commit(
            &actor,
            &body.school_id,
            &repo_id,
            &body.branch,
            &message,
            &changes,
        )
        .await?;
    Ok(Json(serde_json::json!({
        "imported": ids.len(),
        "stableIds": ids,
        "commitHash": commit.hash,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemDetailQuery {
    school_id: String,
    repo_id: String,
}

/// GET /api/items/{stable_id} —— 读取题目完整内容（含选项、答案、解析）。
/// 检索接口只返回 L2 字段；本题详情供教师查看与编辑，同样强制 school_id 隔离。
async fn get_item_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(stable_id): Path<String>,
    Query(query): Query<ItemDetailQuery>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&state, &headers).await?;
    require_school(&actor, &query.school_id)?;
    let item = state
        .store
        .get_item(&query.school_id, &query.repo_id, &stable_id)
        .await?
        .ok_or(ApiError(ItemError::NotFound))?;
    let blob = state
        .store
        .get_blob(&query.school_id, &item.current_blob)
        .await?
        .ok_or(ApiError(ItemError::NotFound))?;
    let content: ItemContent = serde_json::from_value(blob.content)
        .map_err(|_| ApiError(ItemError::Internal))?;
    Ok(Json(serde_json::json!({
        "stableId": item.stable_id,
        "repoId": item.repo_id,
        "schoolId": item.school_id,
        "blobHash": item.current_blob,
        "content": content,
    })))
}
