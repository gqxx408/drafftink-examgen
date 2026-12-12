# 校本题库与组卷技术设计

> 对齐《Fedora + 自研组件驱动的校本教学与行政一体系统建设提案》
>
> 面向初中 / K12 校本场景 · 中心化服务 + PostgreSQL + Git 对象层 · Rust + Tauri 2 + Vue 3
>
> 版本：v2.0（替代 v1.0）　｜　修订日期：2026-12-07

---

## 摘要（先看结论）

1. **定位**：题库与组卷（`sharing`）是提案产品矩阵中的**主数据域**，本地数据形态为 PostgreSQL + Git 对象层，角色是题目版本管理、组卷与 CTT 质量回写。它不是独立工具，而是 L3 产品域的一员，只通过 L2 契约（统一身份、事件契约、contracts crate）与错题本、作业、白板、IM、行政域协同。
2. **两条红线**：业务数据不集中——不建全校共享业务大库，跨产品只传引用、哈希与签名卡券；文档格式必须开放——试卷与归档材料统一 ODF（`.odt`），公式以 MathML 保存，禁止把私有格式作为归档主本。
3. **版本管理做成 Git 式**：题库仓库 = 内容寻址的对象库（blob / tree / commit / tag）+ 可移动的分支引用（ref）。每次修改生成 commit，形成有向无环图（DAG）；支持分支、合并、字段级三方合并、冲突标记、回溯（revert / reflog）与标签（tag）。教师改题先提交到自己的分支，经合并请求审核后再入 `main`。
4. **组卷是约束求解，不是随机抽题**：以双向细目表（知识点 × 难度 × 题型 × 分值）为蓝图，先分桶筛候选，再用局部搜索求近似最优解，输出试卷 + 答题卡 + 组卷报告；支持 A/B 平行卷与知识点覆盖校验。
5. **公式资产是人工校对闭环**：OCR 只产出草稿与 `$$?$$` 占位（FormulaSlot），不做自动 LaTeX；经过归一化与 KaTeX 二维预览、教师确认后才生成 FormulaAsset。**未校对的资产禁止入库**，这是工作流边界，不是单纯加一个 API。
6. **三种通信各管一件事**：深链 + 能力卡券负责跳转与引用（试卷卡）；事件总线 + outbox 负责跨产品状态变化通知；同步 API 负责按稳定 ID 拉取内容。不设万能总线，事件正文只放 ID 与哈希，绝不放成绩、公式全文或学生个人信息。
7. **身份与权限**：接入 `drafftink-id` 的 RS256/JWKS 短 token，产品侧只验签不查库；四道闸门（Tauri capability → command 验 token → RBAC + 数据域 → 存储层行级过滤）默认拒绝。L3 成绩与评语字段加密、独立密钥、不进搜索索引与事件正文。
8. **技术栈与验收**：沿用六边形分层（`ports → domain → core → storage-postgres`），core 零 I/O、DTO 收敛于 contracts、稳定错误码、错误信息不含密钥；所有编译验证使用 release（`cargo build --release` / `cargo clippy --release` / `cargo test --release`，前端 `vue-tsc` + `npm run build`）。验收对齐提案的公式识别、离线可用性、权限隔离与文档可读性四项指标。
9. **教师接受度分层，Git 必须隐身**：减负类功能（检索、组卷、排版）欢迎，协作 / 版本类功能有心理门槛，AI 生成类存在主体性顾虑。UI 用“我的草稿 / 提交审核 / 查看改动 / 恢复上一版”替代 Git 术语——详见第十一章。

---

## 一、在一体系统中的位置

### 1.1 产品矩阵中的 sharing

| 产品域 | 本地数据形态 | 在一体系统中的角色 | 与本产品的接口 |
|---|---|---|---|
| 错题本 mistakes | 离线单文件 `.db` + 附件 | 学习诊断终端；公式资产的产出与校对入口 | 接收试卷卡，按 `paper_id + commit` 拉结构；回写 `FormulaAsset` |
| 作业 homework | SQLite / P2P 离线同步 | 作业下发、提交与成绩网格 | 接收 `timetable.changed`；成绩录入复用本产品的题目版本 |
| 无限画布白板 notes | 本地 `.drn` 二进制快照 | 板书、批注与不可变快照分享 | 白板卡与本产品试卷卡共用能力卡券机制 |
| **题库与组卷 sharing** | **PostgreSQL + Git 对象层** | **题目版本管理、组卷与 CTT 质量回写** | 本节设计对象 |
| 校本 IM | 关系库 + Redis + MinIO | 通信、通知、能力卡券与深链入口 | 承载试卷卡深链；卡券由 `drafftink-id` 签发 |
| 行政域 admin | 独立库 + 行级权限 | 课表、考勤、成绩录入、资产 | 课表变更事件；成绩数据分级隔离 |

### 1.2 三层结构

| 层 | 内容 | 本产品的依赖方式 |
|---|---|---|
| L1 基座 | Fedora 操作系统、安全更新、LibreOffice 文档能力 | 服务端部署在 Fedora Server；ODF 转换与渲染用 LibreOffice headless |
| L2 契约 | `drafftink-id`、事件契约、`drafftink-contracts` crate | 只依赖这一层做身份、事件与 DTO，不查任何产品业务库 |
| L3 产品域 | 六个产品独立演进 | 本产品独立持有 PG 与 Git 对象层，不共享业务库 |

### 1.3 目标与非目标

**目标**：解决初中题库“散、乱、无版本、难复用、组卷靠手工拼”的痛点，让教研组能共建共享、每次改动可追溯、试卷按蓝图自动生成且可复现，并与错题本形成公式资产闭环。

**非目标**（本期）：在线考试与阅卷（由其他系统通过 API 回写统计）、AI 自动出题（仅做“草稿生成 + 人工审核”接口预留）、跨校题库交易、实时协同编辑。

### 1.4 名词表

| 名词 | 含义 |
|---|---|
| Item（题目） | 一道题，含题干、选项、答案、解析、知识点、难度、题型、分值等 |
| Repository（仓库） | 一个题库仓库，通常对应“学校 / 学科 / 学年”，如 `math-g7` |
| Branch（分支） | 指向某个 commit 的可移动指针，如 `main`、`teacher/zhangsan` |
| Commit（提交） | 一次原子变更，含 tree 指针、父提交、作者、时间、说明 |
| Tree | 某一时刻仓库全部题目的快照（文件名 → blob 哈希的映射） |
| Blob | 题目内容的不可变字节串，由内容哈希命名（SHA-256） |
| 三方合并 | 给定共同祖先 base、我方 ours、对方 theirs，自动合并非冲突改动 |
| 合并请求（MR） | 请求把一个分支合并进目标分支，触发审核与检查 |
| Blueprint（双向细目表） | 组卷蓝图：知识点 × 难度 × 题型的题量 / 分值约束矩阵 |
| FormulaSlot | 公式占位槽；OCR 只产出 `$$?$$` 占位与来源图引用 |
| FormulaAsset | 人工校对确认后的公式资产，含 `latex`、`svg`、`source_mistake_id`、`reviewed_by` |
| capability 卡券 | 签名、限受众、带过期与 `jti` 的跨产品引用凭证 |
| outbox | 离线产品本地事件暂存表，联网后按 `event_id` 幂等重放 |
| ODF | Open Document Format，ISO/IEC 26300，含 `.odt` / `.ods` / `.odp` |
| 引用键 | `paper_id + commit`、`sid`、`doc_hash`、`node_id`、`event_id` |

---

## 二、功能全景

### 2.1 功能矩阵

| 域 | 功能 | 说明 | 优先级 |
|---|---|---|---|
| 题目 | 题目 CRUD | 题干、选项、答案、解析、题型、难度、分值、来源、原创/改编标记 | P0 |
| 题目 | 富媒体 | 图片、音频、视频存对象存储，题目中只存引用哈希；公式走 FormulaAsset | P0 |
| 题目 | 知识点树 | 多级知识点（章 → 节 → 考点），对齐本校在用教材与中考考纲，一题可挂多知识点 | P0 |
| 检索 | 全文检索 | PG `tsvector` + 中文分词（`zhparser` / `pgroonga`），题干 + 解析可搜；L3 字段不进索引 | P0 |
| 检索 | 组合筛选 | 知识点、难度、题型、年份、来源、审核状态、标签、作者、使用次数 | P0 |
| 检索 | 相似 / 去重 | 内容哈希精确去重 + `pg_trgm` 相似查重，导入时提示重复 | P1 |
| 版本 | Git 式提交 | commit / branch / diff / log / blame / revert / tag / reflog | P0 |
| 版本 | 三方合并 | 分支合并时字段级三方合并，冲突以 JSON Pointer 标记并人工解决 | P0 |
| 版本 | 合并请求审核 | 教研组 review → 合并进 `main`；受保护分支禁止直推 | P0 |
| 公式 | 归一化与预览 | 调用 contracts 的 `norm_latex()`；KaTeX 二维预览 + 三档判定 | P0 |
| 公式 | 校对入库 | 人工确认后生成 FormulaAsset，未校对禁止入库，留 `reviewed_by` | P0 |
| 组卷 | 双向细目表 | 可视化配置知识点 / 难度 / 题型矩阵与分值约束 | P0 |
| 组卷 | 智能组卷 | 约束求解生成试卷，支持“换一批”“锁定某题后重算”，可取消 | P0 |
| 组卷 | 手动微调 | 拖拽换题、替换、调序、改分值，实时校验蓝图偏差 | P0 |
| 组卷 | 平行卷 | 生成 A/B 卷，校验难度与知识点分布等值、题目不重复 | P1 |
| 组卷 | ODF 输出 | `.odt` 试卷 + 答题卡 + 组卷报告；公式以 MathML 写入 `content.xml` | P0 |
| 统计 | 题目质量 | 使用率、难度系数 P、区分度 D、正确率、错因分布（阅卷回写） | P1 |
| 协同 | 试卷卡 | 生成含 `paper_id + commit + sid` 的卡券，供 IM 深链打开 | P0 |
| 协同 | 事件发布 | `paper.published` / `formula.exported`，正文只放 ID 与哈希 | P0 |
| 管理 | 权限 / 审计 | 四道闸门；L3+ 字段加密与双人复核；全量审计 | P0 |
| 管理 | 导入导出 | Word / Excel / 题库 XML 导入；按分支 / tag 导出 | P1 |

### 2.2 关键用户流程

**改题流程**：教师从 `main` 切出 `teacher/<name>` 分支 → 编辑题目（本地可离线）→ 本地 commit → 联网 push → 发起 MR → 教研组长看 diff → 三方合并 → 无冲突则合入 `main`，有冲突则标注字段由双方解决 → 发布 tag（如 `v2026-autumn`）。

**组卷流程**：选仓库与 tag / 分支 → 配置双向细目表 → 智能组卷 → 检查覆盖率与难度分布 → 手动微调 → 锁定 → 导出 `.odt` 试卷 + 答题卡 → 生成本次组卷的 commit，记录用了哪些题的哪个版本与随机种子（保证试卷可复现）。

**试卷卡分享流程**：教师对一份已发布试卷生成卡券 → `drafftink-id` 签发 capability（限受众 `mistakes` / `im`，带 `exp` 与可撤销 `jti`）→ IM 中出现试卷卡 → 错题本点开深链，按 `paper_id + commit` 从本产品同步 API 拉结构 → 建立 `source` 溯源引用，不复制整份卷子。

**公式入库流程**：错题本 OCR 产出 FormulaSlot（`$$?$$` 占位）→ 调用 contracts 的 `norm_latex()` 归一化 → KaTeX 渲染二维预览 → 教师判定三档（AutoFilled / NeedsReview / Empty）→ 确认后生成 FormulaAsset 并发布 `formula.exported` → 本产品组卷侧可插入已校对资产；未校对资产一律不可见。

---

## 三、总体架构

### 3.1 部署视图

```
┌────────────────────────────── 校内网络 / 私有化部署 ──────────────────────────────┐
│                                                                                    │
│  ┌────────────────────┐   HTTPS   ┌──────────────────────────────────────────┐   │
│  │ 教师端 Tauri 2 应用 │◄────────►│  Rust 服务端 (axum)                       │   │
│  │ - Vue 3 + Pinia    │           │ - 统一身份验签 / 四道闸门 / 审计          │   │
│  │ - 本地 SQLite 副本 │           │ - 题库 / Git 版本 / 组卷 / 公式资产       │   │
│  │ - 离线草稿 + outbox│           │ - 检索 / 合并 / ODF 导出                  │   │
│  └─────────┬──────────┘           └──────────────┬───────────────────────────┘   │
│            │ 深链 + 卡券                          │ sqlx                           │
│            ▼                                      ▼                                │
│  ┌────────────────────┐   ┌──────────────┐   ┌──────────────┐   ┌──────────────┐ │
│  │ drafftink-id       │   │ PostgreSQL   │   │ Redis        │   │ MinIO/S3     │ │
│  │ RS256/JWKS 短 token│   │ 业务表       │   │ 组卷任务队列 │   │ 图片音频     │ │
│  │ capability 签发撤销│   │ Git 对象层   │   │ 事件缓存     │   │ ODF 归档     │ │
│  └────────────────────┘   │ FTS / trgm   │   └──────────────┘   └──────────────┘ │
│                            └──────────────┘                                        │
│  ┌────────────────────────────────────────────────────────────────────────────┐   │
│  │ L2 契约层：drafftink-contracts（DTO / 事件 / 错误码 / norm_latex）          │   │
│  └────────────────────────────────────────────────────────────────────────────┘   │
└────────────────────────────────────────────────────────────────────────────────────┘
```

- **服务端**：Rust + axum + Tokio；数据库访问用 sqlx（编译期校验 SQL，配 PG 特性）。
- **客户端**：Tauri 2 + Vue 3 + TypeScript + Pinia；本地 SQLite（rusqlite bundled）缓存题库快照与离线草稿。
- **同步**：客户端本地 commit 先落地；联网后 `fetch`（拉取远端 ref）+ `push`（推送本地 commit）+ 三方合并，冲突留待人工解决。离线期间的跨产品状态变化写入本地 outbox，联网后按 `event_id` 幂等重放。
- **文档**：Fedora 自带 LibreOffice，服务端用 headless 做 ODF 转换与校验；试卷归档附带格式清单与校验哈希。

### 3.2 Crate 分层（六边形 / Ports-Adapters）

| Crate | 职责 | 依赖约束 |
|---|---|---|
| `drafftink-contracts` | 跨产品 DTO、事件 DTO、错误码、版本号、`norm_latex()` 唯一事实来源 | 零 I/O、零 FFI、不取系统时间 |
| `item-ports` | traits + DTO（跨端共享），复用 contracts 类型 | 零 I/O，不依赖实现 |
| `item-domain` | 实体与规则：题目、知识点树、蓝图、commit DAG、三方合并算法 | 只依赖 ports / contracts |
| `item-core` | 业务编排：改题、提交、合并、组卷、公式入库、导入导出 | 依赖 ports，条件无关 |
| `item-storage-pg` | sqlx + PostgreSQL 实现 Repo trait，含 Git 对象层与 FTS | 实现 ports |
| `item-search` | PG FTS / trgm 检索封装 | 实现 ports |
| `item-export` | ODF（`.odt` + MathML）试卷 / 答题卡渲染 | 实现 ports |
| `item-api` | axum 路由、身份验签、四道闸门、错误码映射 | 组装以上各层 |

> 验收规范：core 层零 FFI / 零 I/O 依赖；跨语言 DTO 收敛于 contracts；稳定错误码；错误信息不得包含密钥或凭据；桌面与 Web 端行为一致；全部 release 编译验证。

### 3.3 统一身份接入

本产品**不实现身份**，只验签：

- `drafftink-id` 通过 `/.well-known/jwks.json` 发布 RS256 公钥，JWT header 带 `kid`；本产品按 `kid` 缓存公钥并支持轮换。
- 解码到 `drafftink_contracts::AccessClaims`，调用 `validate_at(now, Some("sharing"), Some(iss))` 复用统一口径；`aud` 必须是 `sharing`，防止 token 串用。
- `scope` 携带 `school_id / class_ids / subject_ids`；家长端 scope 仅含 `student:<id>`，本产品不提供家长入口。
- 能力卡券解码到 `CapabilityClaims`，调用 `validate_at(now, aud, resource)` 后，**必须额外查撤销状态**——签名有效不等于卡券仍有效。

### 3.4 四道闸门

```
Tauri capability（前端可调用哪些 command）
  ↓ Rust command 验短 token（aud 是否匹配 sharing）
  ↓ 服务层 RBAC + 数据域（school_id / class_ids / subject_ids）
  ↓ 存储层行级过滤（PG RLS 或 Repo 强制条件），默认拒绝
```

四道闸门缺一不可。PG 表统一带 `school_id`，Repo 层强制拼入数据域条件；受保护分支与 L3 字段再加独立约束。

---

## 四、三种通信方式

### 4.1 深链 + 能力卡券

| 项 | 约定 |
|---|---|
| 协议 | `drafftink://` |
| 试卷卡 | `{ type: "paper", paper_id, commit, sid, capability }` |
| 卡券 | `drafftink-id` 签发，`aud` 限受众，`exp` 短过期，`jti` 可撤销 |
| 规则 | 只传引用，不复制整份卷子；跨产品深链必须先验卡券再拉内容 |

错题本收到试卷卡后，按 `paper_id + commit` 通过同步 API 拉结构，建立 `source` 溯源引用；卷子内容变更产生新 commit，引用不漂移。

### 4.2 事件总线 + outbox

本产品发布的事件：

| 事件 | topic | 正文（仅 ID / 哈希） |
|---|---|---|
| 试卷发布 | `paper.published` | `paper_id`, `commit`, `doc_hash`, `school_id` |
| 公式导出 | `formula.exported` | `asset_id`, `content_hash`, `source_mistake_id`, `reviewed_by` |

本产品订阅的事件：`grade.updated`（回写题目质量分）、`timetable.changed`（教学进度影响组卷排除集）。

硬约束：

- 事件正文**禁止**包含成绩、评语、公式全文、学生个人信息；
- 离线产品本地 outbox 暂存，联网后按 `event_id` 幂等重放；
- 处理因果依赖：例如先收到 `grade.updated` 时暂存，待 `paper.published` 到达后再处理；
- 消费端设置终止条件，避免 `timetable.changed` 与作业/考勤之间循环依赖。

### 4.3 同步 API 按引用拉

需要内容时按稳定 ID 获取，不在事件里夹带正文：

- `paper_id + commit` → 试卷结构与题目版本；
- `sid` → 单题稳定 ID；
- `asset_id + content_hash` → 已校对的 FormulaAsset；
- `event_id` → 幂等去重键。

### 4.4 不设万能总线

三种机制各有边界，不做统一消息中间件抽象：深链解决“跳到哪”，事件解决“发生了什么”，同步 API 解决“内容是什么”。任何试图把正文塞进事件的做法都要拒绝——这是数据主权红线的一部分。

---

## 五、Git 式版本管理设计（核心）

### 5.1 为什么是 Git 式，以及边界

Git 的本质是：**内容寻址的不可变对象库 + 指向快照的可移动引用**。对题库的价值：

- 每次改动可追溯、可回溯（revert）、可归因（blame / author）；
- 多人并行改题不互相覆盖（分支 + 三方合并）；
- 试卷可复现（引用某个 commit / tag 的题目版本）；
- “审核后发布”天然对应 MR → merge → tag。

**边界**：Git 擅长文本行级 diff；题目是结构化 JSON，行级 diff 会产生无意义冲突。因此本方案实现**字段级三方合并**（见 5.5），而非照搬 Git 的文本 diff。

### 5.2 对象模型

| 对象 | 存储 | 关键字段 | 说明 |
|---|---|---|---|
| Blob | PG 表 `git_blob` | `hash`(PK), `kind`, `content jsonb`, `size`, `created_at` | 题目 / 资产内容的不可变快照，`hash = SHA-256(canonical_json(content))` |
| Tree | PG 表 `git_tree` | `hash`(PK), `entries jsonb` | 快照：`[{path: item_id, mode, blob_hash}]`，路径即题目稳定 ID |
| Commit | PG 表 `git_commit` | `hash`(PK), `tree_hash`, `parent_hashes text[]`, `author`, `message`, `created_at` | DAG 节点；首提交无 parent，合并提交 2 个 parent |
| Ref | PG 表 `git_ref` | `repo_id`, `name`, `target_hash`, `is_branch`, `updated_at` | 分支 / tag 都是可移动指针；受保护分支标记 `protected` |
| Tag | PG 表 `git_tag` | `name`, `target_hash`, `annotation`, `tagger`, `created_at` | 附注标签，标记发布版本 |
| Reflog | PG 表 `git_reflog` | `ref_name`, `old`, `new`, `actor`, `reason`, `created_at` | 安全网，可恢复误操作 |

**内容寻址与去重**：相同内容得到相同 hash，只存一份 blob；Canonical JSON（键排序、去空白、统一数字格式）保证跨端哈希一致。**大文件（图片 / 音频）不进 blob 表**，blob 中只存对象存储的 `content_hash` 与 MIME，避免 DB 膨胀（借鉴 Git LFS 思路）。公式引用的是已校对的 FormulaAsset `asset_id + content_hash`，不内嵌 LaTeX 全文。

**Tree 的结构共享**：完整 tree 会随题目数增长而变大。采用分层 tree（按知识点 / 学科前缀分目录）+ 增量存储：未变更子树复用原 hash，只写变化路径的新 tree（与 Git pack / Dolt Prolly Tree 同理）。

### 5.3 核心表结构（PG DDL 示意）

```sql
-- 仓库与题目（所有表带 school_id 供 RLS 与 Repo 强制过滤）
CREATE TABLE repo (
  id             BIGSERIAL PRIMARY KEY,
  school_id      BIGINT NOT NULL,
  name           TEXT   NOT NULL,
  default_branch TEXT  NOT NULL DEFAULT 'main',
  UNIQUE(school_id, name)
);
CREATE TABLE item (
  id           BIGSERIAL PRIMARY KEY,
  school_id    BIGINT NOT NULL,
  repo_id      BIGINT NOT NULL REFERENCES repo(id),
  stable_id    UUID   NOT NULL,
  current_blob TEXT   NOT NULL,
  CONSTRAINT uq_repo_item UNIQUE(repo_id, stable_id)
);
CREATE INDEX idx_item_repo ON item(repo_id);

-- Git 对象层
CREATE TABLE git_blob (
  hash       TEXT PRIMARY KEY,
  school_id  BIGINT NOT NULL,
  kind       TEXT NOT NULL,
  content    JSONB NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE git_tree (
  hash       TEXT PRIMARY KEY,
  school_id  BIGINT NOT NULL,
  entries    JSONB NOT NULL,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE git_commit (
  hash          TEXT PRIMARY KEY,
  school_id     BIGINT NOT NULL,
  repo_id       BIGINT NOT NULL REFERENCES repo(id),
  tree_hash     TEXT NOT NULL REFERENCES git_tree(hash),
  parent_hashes TEXT[] NOT NULL DEFAULT '{}',
  author_id     BIGINT NOT NULL,
  message       TEXT NOT NULL,
  created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX idx_commit_repo_time ON git_commit(repo_id, created_at DESC);
CREATE TABLE git_ref (
  school_id   BIGINT NOT NULL,
  repo_id     BIGINT NOT NULL REFERENCES repo(id),
  name        TEXT NOT NULL,
  target_hash TEXT NOT NULL REFERENCES git_commit(hash),
  is_branch   BOOLEAN NOT NULL DEFAULT TRUE,
  protected   BOOLEAN NOT NULL DEFAULT FALSE,
  updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY(repo_id, name)
);
CREATE TABLE git_reflog (
  id BIGSERIAL PRIMARY KEY,
  school_id BIGINT NOT NULL,
  repo_id BIGINT NOT NULL, ref_name TEXT NOT NULL,
  old_hash TEXT, new_hash TEXT NOT NULL,
  actor_id BIGINT NOT NULL, reason TEXT, created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE merge_request (
  id BIGSERIAL PRIMARY KEY,
  school_id BIGINT NOT NULL,
  repo_id BIGINT NOT NULL REFERENCES repo(id),
  source_ref TEXT NOT NULL, target_ref TEXT NOT NULL,
  status TEXT NOT NULL,
  base_hash TEXT,
  author_id BIGINT NOT NULL, reviewer_id BIGINT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE merge_conflict (
  mr_id BIGINT NOT NULL REFERENCES merge_request(id),
  stable_id UUID NOT NULL,
  json_pointer TEXT NOT NULL,
  base_value JSONB, ours_value JSONB, theirs_value JSONB,
  resolution JSONB,
  resolved BOOLEAN NOT NULL DEFAULT FALSE
);
CREATE TABLE formula_asset (
  id BIGSERIAL PRIMARY KEY,
  school_id BIGINT NOT NULL,
  asset_id UUID NOT NULL UNIQUE,
  content_hash TEXT NOT NULL,
  latex TEXT NOT NULL,
  svg_ref TEXT NOT NULL,
  source_mistake_id UUID NOT NULL,
  reviewed_by BIGINT NOT NULL,
  reviewed_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- 全文检索（L3 字段不进索引，需在应用层排除）
ALTER TABLE git_blob ADD COLUMN tsv TSVECTOR
  GENERATED ALWAYS AS (to_tsvector('chinese', content::text)) STORED;
CREATE INDEX idx_blob_fts ON git_blob USING gin(tsv);
CREATE INDEX idx_blob_trgm ON git_blob USING gin((content::text) gin_trgm_ops);
```

### 5.4 提交与分支流程

**commit 流程**（原子事务）：

1. 校验 actor 对分支的写权限（`main` 受保护，禁止直推）；
2. 将待提交的题目内容 canonical 化 → 计算 SHA-256 → 写入 / 复用 `git_blob`；
3. 更新受影响路径，写新 `git_tree`（未变子树复用 hash）；
4. 写 `git_commit`：`tree_hash` = 新 tree，`parent_hashes` = 当前 ref 指向的 commit；
5. 原子更新 `git_ref.target_hash` 到新 commit，并写 `git_reflog`；
6. 步骤 2–5 在同一 PG 事务中完成，保证引用与对象一致。

**分支**：创建分支 = 插入一条指向当前 commit 的 ref，**零内容复制**（Git 的核心优势）。切换分支 = 改变客户端工作副本拉取的 ref。

**Tag**：发布时创建附注 tag（如 `v2026-autumn-math`），指向某个 commit。组卷默认基于 tag，保证“这次期中考试用的是哪一版题库”可精确复现。试卷卡里的 `commit` 即取自这里。

### 5.5 三方合并与冲突处理

合并 `source` 进 `target`：

1. 求 **merge-base**：两分支 DAG 的最近公共祖先（PG 递归 CTE 实现）；
2. 对共同祖先 base、我方 ours、对方 theirs 三份题目内容做**字段级**三方合并：
   - 两侧相同改动 → 应用一次；
   - 只有一侧改动 → 采纳该侧；
   - 两侧改了**不同字段** → 都保留（典型：一人改题干、一人改解析）；
   - 两侧改了**同一字段且值不同** → 记入 `merge_conflict`，带 JSON Pointer 路径与三方值；
   - 数组（选项、知识点标签）：按 `id` 匹配合并，或按集合合并（可按字段配置策略）；
3. 无冲突 → 生成合并 commit（两个 parent），更新 ref；
4. 有冲突 → MR 状态置 `conflict`，在 UI 列出冲突字段，由双方逐字段选择 base / ours / theirs 或手工编辑；
5. 解决后写 `resolution`，重新生成合并 commit。

> 实现可参考 `json-merge3` / `@jsondelta/merge` 的思路：基于 JSON Pointer 的路径重叠判定冲突，数组按 id / set / atomic 三种策略，冲突不静默覆盖。Rust 侧用 `serde_json::Value` 自行实现，保持 core 层零 I/O。

**为何不用 LWW 了事**：题库是多人共建，静默覆盖会让教师“改了等于没改”，直接摧毁协作信任（呼应第十一章教师接受度结论）。冲突显式化 + 人工解决是必要成本。

### 5.6 回溯与安全网

- **revert**：生成一个新 commit，其内容 = 目标 commit 的父版本内容（反向变更），不改写历史。
- **reflog**：记录每次 ref 移动，误删分支 / 错误合并可据此恢复——这是 Git 的“安全网”。
- **禁止 rewrite 共享分支**：`main` 上禁止 force-update；个人分支允许 rebase 后再快进合入，保持历史线性便于审查与 bisect。

---

## 六、公式资产工作流

### 6.1 基线评测数据（提案已完成）

以 PP-FormulaNet-S 本地权重在自建印刷体公式测试集上完成基线评测，配套 v3 归一化模块 `latex_norm.py`；评测覆盖 3,075 条样本，推理失败 0 次。

| 指标 | 实测值 | 含义 |
|---|---|---|
| 归一化后 Exact Match | 47.25% | 可直接自动填充的公式占比 |
| 平均归一化编辑距离 | 0.0712 | 字符级差异率，越低越好 |
| ED < 0.1 的样本占比 | 75.3% | 微调或确认即可完成的公式占比 |
| 单张 CPU 推理 | 约 1.4 s | WSL / 无 GPU 环境下的实测速度 |

这组数字是验收基线，必须与评测脚本和数据一并入库，否则无法复现。

### 6.2 归一化唯一事实来源

`norm_latex()` 统一处理空白、字体命令、多余包裹花括号、单字符上下标、分数命令、`\left` / `\right` 与省略号等数学等价写法。

- Python 侧 `latex_norm.py` v3 已通过单元测试；
- Rust 侧实现收敛到 `drafftink-contracts::latex_norm`，**不再放在某个产品自己的 contracts crate**；
- 必须做 Python / Rust 双端一致性测试，以同一组样本逐条比对，Rust 函数是唯一事实来源。

### 6.3 三档判定与预览式确认

识别结果自动填入输入框，并以 KaTeX 渲染为二维公式，再由用户复核；教师无需理解 LaTeX 源码，只需判断“长得对不对”。

| 判定 | 状态 | 用户操作 |
|---|---|---|
| 归一化后 EM = 1 | AutoFilled | 预勾选“确认无误”，一键保存 |
| EM = 0 且 ED < 0.1 | NeedsReview | 标黄建议核对，改几个字符即可 |
| ED ≥ 0.1 | Empty | 标红提示手动输入或重新拍照 |

### 6.4 FormulaAsset 结构

```json
{
  "assetId": "uuid",
  "contentHash": "sha256",
  "latex": "\\frac{a}{b}",
  "svgRef": "minio://formula-assets/<hash>.svg",
  "sourceMistakeId": "uuid",
  "reviewedBy": "actor-id",
  "reviewedAt": "2026-12-07T12:00:00Z"
}
```

### 6.5 硬约束：未校对禁止入库

- OCR 只产出 FormulaSlot 与 `$$?$$` 占位，**不构成真值**；
- 只有人工确认后才生成 FormulaAsset，并写入 `reviewed_by` 与 `reviewed_at`；
- 未校对资产对本产品的组卷接口不可见，API 层强制过滤；
- 发布 `formula.exported` 事件时只带 `asset_id` 与 `content_hash`，不带 LaTeX 全文。

### 6.6 与 ODF / MathML 的闭环

ODF 使用 MathML 表示公式。已校对的 LaTeX 在导出 `.odt` 时转换为 MathML，由 LibreOffice Math 原生呈现；反向亦可从 MathML 解析回 LaTeX 进入校对流程。这使公式在十年后仍可脱离编辑器被程序解析。

---

## 七、组卷算法设计

### 7.1 双向细目表（Blueprint）

组卷输入是一个约束矩阵，而非“给我 20 道题”：

| 维度 | 约束示例 |
|---|---|
| 知识点 | 一元二次方程 30%、二次函数 20%、圆 20% |
| 难度 | 易 : 中 : 难 = 5 : 3 : 2 |
| 题型 | 选择 10、填空 6、解答 4 |
| 分值 | 总分 100，各题分值区间 |
| 时长 | 预估作答时长 ≤ 90 分钟 |
| 排除 | 近 3 次考试已用题、本班刚讲过的题 |
| 覆盖 | 每个一级知识点至少 1 题 |

### 7.2 求解流程

```
Blueprint → 候选分桶 → 约束求解 → 局部优化 → 校验 → ODF 输出
```

1. **候选分桶**：按 (知识点, 难度, 题型) 三元组把题库分桶；每桶内按质量分（正确率、区分度、时效、使用次数）排序；过滤排除集。
2. **约束求解**：从每桶按配额取题，优先高质量、低重复使用；对交叉约束（总分、时长、覆盖率）用**局部搜索 / 模拟退火**求近似解。
   - 适应度函数 = `w1·蓝图偏差 + w2·难度偏差 + w3·重复惩罚 + w4·超时惩罚`；
   - 迭代中允许“换一题”算子，收敛到满足阈值的解。
3. **局部优化**：支持“锁定某题后重算其余”“换一批”“微调分值”。
4. **校验**：总分、题量、时长、知识点覆盖、难度分布、A/B 卷不重复与等值性；校验失败给出具体原因（如“二次函数难题候选不足 2 道”）。
5. **输出**：ODF 试卷 + 答题卡 + 组卷报告（覆盖率、难度分布、来源版本），并生成 commit 记录所用题目版本与随机种子。

### 7.3 工程要点

- **算法放服务端**：组卷是 CPU 密集任务，放 Rust 服务端用 `rayon` 并行求适应度；客户端只发蓝图与收结果，避免 WebView 卡顿。
- **可取消语义**：长任务支持取消（项目 §4 规范）；用任务 ID + 取消令牌，取消后清理 Redis 中的中间状态。
- **可复现**：同一 blueprint + 同一 commit/tag + 同一随机种子 = 同一套卷；种子随试卷一起记录。
- **数据闭环**：阅卷系统通过 `grade.updated` 事件回写每道题的正确率与区分度，更新题目质量分，影响后续组卷排序——这是题库“越用越准”的关键。事件正文只放 ID 与哈希，明细走同步 API。

---

## 八、试卷输出与 ODF 格式

### 8.1 格式规范

| 项 | 规范 |
|---|---|
| 文档交换 | `.odt` 试卷、`.ods` 成绩表、`.odp` 课件；禁止以私有格式作为归档主本 |
| 编辑器 | LibreOffice；服务端 headless 转换与渲染 |
| 公式 | MathML，写入 `content.xml`，可被程序解析生成 |
| 结构 | ZIP 包内 `content.xml` / `styles.xml` / `meta.xml` / `META-INF/manifest.xml` |
| 校验 | 每批归档附带格式清单与校验哈希，验收时脚本可解析正文与 MathML |

### 8.2 导出流程

1. 组卷结果（题目版本列表 + 蓝图 + 种子）→ 渲染层；
2. Rust 侧直接生成 `content.xml`，公式由已校对 LaTeX 转 MathML；
3. 打包为 `.odt`，附带答题卡与组卷报告；
4. 写 `paper.published` 事件，正文只含 `paper_id / commit / doc_hash / school_id`；
5. 归档文件写入对象存储，路径与哈希登记到试卷记录。

### 8.3 试卷卡与不可变快照

试卷以 commit 指向不可变版本；分享时以 `doc_hash` 指向对象存储快照，卡券签发给指定受众。接收方按引用拉取，不复制整份卷子到自己的业务库。

### 8.4 存量文档迁移

存量私有格式文档用 LibreOffice headless 批量转 ODF，转换后抽样校验公式与版式；转换脚本与抽样结果纳入版本管理，作为数据迁移的可审计证据。

---

## 九、API 设计（要点）

### 9.1 题库与版本 API

| 方法 | 路径 | 说明 |
|---|---|---|
| POST | `/api/repos` | 创建仓库 |
| GET | `/api/repos/{id}/items` | 列表（支持筛选 / FTS / 分页） |
| POST | `/api/repos/{id}/items` | 新建题目（写入工作副本） |
| POST | `/api/repos/{id}/commits` | 提交（body: 变更集 + message + branch） |
| GET | `/api/repos/{id}/commits` | 提交历史（log） |
| GET | `/api/repos/{id}/diff?from=&to=` | 两版本差异 |
| GET | `/api/repos/{id}/items/{sid}/blame` | 逐字段归因 |
| POST | `/api/repos/{id}/branches` | 创建分支 |
| POST | `/api/repos/{id}/merge-requests` | 发起合并请求 |
| POST | `/api/mr/{id}/resolve` | 解决冲突字段 |
| POST | `/api/mr/{id}/merge` | 执行合并（受保护分支需 reviewer） |
| POST | `/api/repos/{id}/tags` | 打发布标签 |
| POST | `/api/repos/{id}/revert` | 反向提交 |
| POST | `/api/repos/{id}/pull` / `push` | 客户端增量同步（按 commit 哈希） |

### 9.2 组卷与公式 API

| 方法 | 路径 | 说明 |
|---|---|---|
| POST | `/api/papers/generate` | 智能组卷（返回任务 ID） |
| GET | `/api/papers/tasks/{id}` | 查询组卷任务状态 / 取消 |
| POST | `/api/papers/{id}/export` | 导出 ODF 试卷 / 答题卡 |
| POST | `/api/items/{sid}/stats` | 阅卷数据回写（质量分更新） |
| POST | `/api/formula/normalize` | 调用 contracts `norm_latex()` 归一化 |
| POST | `/api/formula/assets` | 人工确认后生成 FormulaAsset |
| GET | `/api/formula/assets/{id}` | 按引用拉取已校对资产 |

### 9.3 引用与事件 API

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/papers/by-ref?paperId=&commit=&sid=` | 按引用拉试卷结构（深链落地） |
| POST | `/api/capabilities` | 签发试卷卡卡券（限受众 / 过期 / 可撤销） |
| GET | `/api/events/outbox?after=` | 离线客户端拉取待重放事件 |
| POST | `/api/events/ack` | 按 `event_id` 确认幂等消费 |

### 9.4 错误码规范

稳定错误码（如 `CONFLICT_UNRESOLVED`、`BRANCH_PROTECTED`、`BLUEPRINT_INFEASIBLE`、`FORMULA_UNREVIEWED`、`CAPABILITY_EXPIRED`、`EVENT_SEQUENCE_STALE`），错误信息中不得出现密钥 / 凭据 / 完整连接串。程序按 `code` 分支，消息只给人看。

---

## 十、安全与合规

### 10.1 数据主权

- PG / Redis / MinIO 全部部署在校内；不依赖外部 SaaS；
- 学生作答原图、成绩明细不进入事件正文，也不因“同步”被复制到无关产品数据库；
- 题目中的学生相关信息最小必要采集；外部模型不进入本产品的必经链路。

### 10.2 敏感分级

| 级别 | 数据举例 | 强制措施 |
|---|---|---|
| L1 | 题库元数据、仓库配置 | 常规审计 |
| L2 | 题目、知识点、组卷蓝图 | 学校 / 学科数据域过滤 |
| L3 | 成绩、评语、阅卷明细 | 字段加密、独立密钥、不进搜索索引与事件正文；发布双人复核 |
| L4 | 健康、人事（不在本产品） | 最小授权 + append-only 审计 + 独立入口 |

### 10.3 必须留痕 / 禁止落库

**必须留痕**：成绩发布、合并请求审核、公式资产确认、卡券签发与撤销、身份源触发的会话剔除、所有 commit 与 ref 移动。

**禁止落库**：事件正文中的成绩与个人信息、未校对的 OCR 结果作为真值、家长端可见的群消息正文。

### 10.4 认证与授权

- 对接 `drafftink-id`，RS256/JWKS 短 token，aud 限定 `sharing`；
- RBAC：校级管理员 / 教研组长 / 教师个人空间隔离；
- 离职、毕业由身份源触发 token 撤销与会话剔除，不依赖各产品自行清理；
- 全量操作日志（谁在何时改了哪题的哪个字段），满足等保 2.0 与 PIPL；未成年人信息单独同意。

### 10.5 长期可读性作为合规指标

验收不只看“今天能否打开”，还要看“十年后能否程序化读取”：归档文档以 ODF 存储，结构为公开 XML；公式以 MathML 保存，可脱离编辑器解析；每批归档附带格式清单与校验哈希。

---

## 十一、教师接受度分析

> 题库 + 组卷工具比 IM 更“专业”，也更接近教师的核心业务。接受度呈现明确的**功能分层**：减负类功能欢迎，协作 / 版本类功能有心理门槛，AI 生成类功能存在信任与主体性顾虑。这直接决定推广策略。

### 11.1 总体数据

| 数据 | 含义 |
|---|---|
| 《2025 年中国中小学教师数字素养年度报告》：81% 教师表示 AI 能节省备课时间 | 大方向认可 |
| 某调查报告：备课环节 AI 应用率 84.74%，为各场景最高 | 备课是最大痛点，也是最佳切入点 |
| 教师对效益评分（5 分制）：备课效率 4.16、减轻负担 4.13 | 主观认可度高 |
| 扬州大学刘佳调研：作业批改、学情分析等“减负类”接受度最高；交互式学习环境 / 多智能体协同培训难度显著上升 | 接受度与“是否直接省时间”强相关 |

### 11.2 接受度的三层分化

| 层级 | 功能 | 教师态度 | 原因 |
|---|---|---|---|
| 欢迎 | 检索、组卷、自动排版、批改回写、学情报告 | 高 | 直接省时间。痛点明确：“慢在找题和改题，不在出题” |
| 有门槛 | Git 式版本、分支合并、MR 审核、多人共建 | 中低，需引导 | 与个人备课惯性冲突；术语陌生；担心在公开 diff 中暴露不足 |
| 有顾虑 | AI 自动出题 / 生成教案 | 分化 | 可作“初稿”不可作定稿；79.65% 教师最大顾虑是生成内容的准确性与可靠性 |

### 11.3 核心阻力

1. **身份焦虑与技能焦虑**：不只是不会用，更担忧过度依赖技术使教学思维退化、在技术浪潮中被边缘化。
2. **主体性顾虑**：“AI 给出标准化答案，总按它调整，课堂会失去自己的风格和灵气”——教师需要保留教学主导感。
3. **协作的心理安全**（对 Git 式功能最关键）：担心在公开研讨中暴露不足而产生防御心理；缺乏心理安全时不可能有真实的专业碰撞。“被代表”会让教师形成“反正说了也不算”的消极心态。
4. **适配鸿沟**：50.37% 教师认为 AI 工具“难以与现有课程/教材有效结合”是最大难题；49.75% 指出“缺乏时间学习与摸索”。
5. **责任与信任**：生成内容出错时责任链条是否清楚、审校记录能否查到人；数据口径打架会让教师干脆不信。

### 11.4 对本设计的直接启示

| 设计点 | 对应措施 |
|---|---|
| 先做减负，后做协作 | 先上线检索 / 组卷 / ODF 排版，再上分支 / MR；不要把 Git 概念作为第一屏 |
| 藏起 Git 术语 | UI 用“我的草稿”“提交审核”“查看改动”“恢复上一版” |
| PC 端保留“一键组卷” | Tauri 客户端提供轻量入口，避免多学一套操作 |
| AI 只作初稿 + 人工审校 | 明确哪些数据可进、哪些结论必须人工确认；审校记录留痕可查到人 |
| 保护心理安全 | MR 审核定位为“对事不对人”的教研对话；不把使用频次、提交数纳入考核；允许个人分支不公开 |
| 分层培训 | 对年轻教师鼓励深度探索；对教龄较长教师先让其看到切实减负；用“手把手 + 当场有产出”替代功能演示 |
| 与教材对齐 | 知识点树必须对齐本校在用教材与中考考纲；标签体系由教研组共同制定且可演进 |

> **结论**：教师接受度的公式是 **“立刻省下的时间 × 与现有教材的贴合度 × 主导感”**。Git 式版本管理是工程上的正确选择，但对教师必须**隐身于底层**——让他们看到的是“我的草稿、审核、改动历史、一键恢复”，而不是一套需要学习的版本控制术语。谁把 Git 推到教师面前，谁就输了。

---

## 十二、实施路线（对齐提案 M1–M6）

| 提案阶段 | 本产品交付 | 验证 |
|---|---|---|
| **M1 契约与身份** | 接入 `drafftink-contracts`；`norm_latex()` 上移为唯一事实来源并完成 Python/Rust 一致性测试；服务端骨架、PG schema、Tauri 壳、身份验签 | release 编译 + 归一化一致性测试 |
| **M2 IM 深链卡片** | 试卷卡（含 `paper_id + commit + sid`）、卡券签发校验、按引用拉接口；`.odt` 不可变快照 | 深链端到端、卡券受众/过期/撤销测试 |
| **M3 OCR 公式资产** | FormulaSlot 占位、KaTeX 预览式确认、三档判定、FormulaAsset 生成与过滤；`formula.exported` 事件 | 未校对资产不可入库；评测基线复现 |
| **M4 事件总线与 outbox** | 本地 outbox、`event_id` 幂等重放、因果依赖暂存；按 `paper_id + commit` / `sid` 拉内容 | 乱序重放不丢不重；事件正文无敏感字段 |
| **M5 行政域** | 与 admin 的课表变更事件对接；成绩录入复用题目版本；`@drafftink/ui` 组件抽取 | 跨产品数据域隔离；无业务库直连 |
| **M6 权限与格式验收** | PG RLS / Repo 强制条件；L3 字段加密、双人复核、append-only 审计；ODF 模板与批量转换归档 | 权限隔离、文档可读性两项验收指标 |

> 本产品内部可再细分 M0 基座（服务端骨架 + PG schema + 认证），作为 M1 的前置。

---

## 十三、验收指标

对齐提案 12.4 节，并补充本产品特有指标：

| 指标 | 验收口径 |
|---|---|
| 公式识别基线 | EM ≥ 47%、ED < 0.1 占比 ≥ 75%、推理失败 0；评测脚本与数据入库可复现 |
| 离线可用性 | 断网下可完整录入与本地 commit，联网后事件不丢不重 |
| 权限隔离 | 家长端仅见本人子女；L3+ 数据不进事件正文与搜索索引 |
| 文档可读性 | 归档 ODF 可由脚本解析出正文与 MathML 公式 |
| 版本可复现 | 同一 blueprint + commit/tag + 随机种子产出同一套卷 |
| 合并正确性 | 并发改题不丢失；同字段冲突正确标记，无静默覆盖 |
| 组卷可行性 | 蓝图无解时给出具体缺口；可行解满足覆盖率与难度分布阈值 |

---

## 十四、风险与对策

| 风险 | 说明 | 对策 |
|---|---|---|
| 结构化数据合并复杂 | 题目是非线性 JSON，三方合并规则多 | 字段级合并 + JSON Pointer 冲突标记；数组按 id / set / atomic 分类处理；小步提交降低冲突面 |
| 存储膨胀 | blob 不可变 + 每次提交新 tree | 内容寻址去重；大文件走对象存储；定期 GC / 压缩旧对象 |
| PG FTS 中文分词 | `zhparser` / `pgroonga` 需评估与运维 | 试点阶段对比召回率与维护成本；备选 `pg_trgm` + 应用层分词 |
| 组卷不可行 | 题库不足时蓝图无解 | 求解器返回具体缺口，支持放宽约束 / 降级组卷 |
| 事件重放乱序 | 离线产品重放顺序不确定 | outbox + `event_id` 幂等 + 因果依赖暂存；消费端设终止条件避免循环 |
| 公式被误当真值 | OCR 输出直接进入题库 | FormulaSlot 占位 + 强制人工校对 + `reviewed_by` 留痕；未校对资产 API 层过滤 |
| ODF 转换失真 | 存量文档与公式在转换中退化 | LibreOffice headless 批量转换 + 抽样校验公式与版式；转换脚本纳入版本管理 |
| 教师接受度 | Git 术语有门槛、协作暴露顾虑 | 先减负后协作；术语隐藏于“草稿/审核/改动历史”；分层培训；不把使用频次当考核 |
| 押注 Beta 组件 | Doltgres 尚未稳定 | 自建 PG 上的轻量 Git 层，Dolt 仅作设计参考 |

---

## 十五、参考来源

1. 《Fedora + 自研组件驱动的校本教学与行政一体系统建设提案》：两条技术红线、产品矩阵、三层结构、四道闸门、三种通信、公式工作流、行政域与权限模型、M1–M6 里程碑与验收指标
2. Git 官方《Git Internals - Git Objects》：blob / tree / commit / tag、内容寻址、SHA-256、pack 文件
3. UT Austin《Git data model》讲义：不可变快照 + 可移动引用、结构共享
4. Dolt 官方文档与解析：Git for Data、Prolly Tree、单元格级 diff、merge 冲突系统表
5. `json-merge3` / `@jsondelta/merge`：JSON 三方合并、JSON Pointer 冲突路径、数组按 id / set 策略
6. PostgreSQL 官方文档：tsvector / GIN 全文索引、pg_trgm、递归 CTE、JSONB
7. OASIS / ISO/IEC 26300：Open Document Format 规范；W3C MathML 规范
8. 项目内部规范：六边形分层、稳定错误码、§4 取消语义、§6 错误信息不含密钥、release 编译验证
9. 教师接受度：《2025 年中国中小学教师数字素养年度报告》（81% 认可 AI 省备课时间）；光明日报 / 央广网《让 AI 成为教师教学的“好助手”》（教师工作司王磊、扬州大学刘佳：减负类接受度最高、身份与技能焦虑、分层培训）；中国网调查报告（备课 AI 应用率 84.74%、效益评分 4.16、准确性顾虑 79.65%、适配鸿沟 50.37%）；集体备课困局相关报道（心理安全、被代表、工具形式化）
