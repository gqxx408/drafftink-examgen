# drafftink-sharing

校本题库与组卷服务。内容寻址的版本管理、约束求解组卷、人工校对公式资产、ODF 归档与事件 outbox。

> 技术栈：Rust + axum + PostgreSQL；纯 Rust ODF 生成（不依赖 LibreOffice 生成，LibreOffice 只做存量转换）。
>
> 分层红线：`ports → domain → core → storage-pg / api`；core 零 FFI、零具体 I/O，时间由 Clock 注入。
>
> 详细设计见 [`校本题库与组卷技术设计-Git式版本管理.md`](校本题库与组卷技术设计-Git式版本管理.md)；产品线四维度总览见 [`../docs/产品线四维度总览.md`](../docs/产品线四维度总览.md)。

## 硬性约束

1. **契约复用**：DTO / 事件 / 错误载荷 / `norm_latex` 全部来自 `drafftink-contracts`，不自造 wire 结构。
2. **身份只验签**：`aud` 固定 `sharing`，JWKS 按 kid 缓存；`validate_at` 是 exp/aud/iss 唯一口径。
3. **内容寻址**：SHA-256 + Canonical JSON；结构化题目字段级三方合并，冲突以 JSON Pointer 显式化，**禁止静默覆盖**。
4. **事件脱敏**：正文只放 ID 与哈希，不放成绩、评语、公式全文、学生个人信息。
5. **公式真值**：OCR 只产 `$$?$$` 占位；人工确认后才生成 FormulaAsset，必须带 `reviewed_by`。
6. **ODF**：归档用 `.odt`，公式写 MathML；**LibreOffice 重存会丢 MathML**，产品导出件不得过 LibreOffice。
7. **错误信息**：稳定码 `E_ITEM_*` 只增不改；消息不得含密钥、凭据或完整连接串。

## Crate 结构（8 个）

| Crate | 职责 |
|---|---|
| `item-ports` | 零 I/O 的 trait + DTO + 稳定错误码 |
| `item-domain` | 纯函数算法：Canonical JSON / Git DAG / 三方合并 / 蓝图求解 / 知识点树 / refine / formula_eval |
| `item-core` | 编排：改题提交合并、组卷、公式入库、事件 outbox、L3 加密与双人复核 |
| `item-crypto` | L3 字段加密：AES-256-GCM，AAD 绑定 school_id/stable_id/key_id |
| `item-export` | 组卷 → ODF 纯转换：LaTeX → MathML、content.xml、ZIP、doc_hash；零 I/O |
| `item-search` | 检索表达式纯构造器，输入永远参数绑定 |
| `item-storage-pg` | PG 适配器，所有 SQL 显式带 school_id，写 ref 用事务 + `FOR UPDATE CAS` |
| `item-api` | axum 路由、身份验签、四道闸门、错误映射；唯一组装层 |

`default-members = ["crates/item-api"]`。

## 一键环境

仓库根提供 `compose.yaml`：PostgreSQL 16 + 按序迁移 + `drafftink-id` + `item-api` + Web 控制台（nginx 统一入口，`/api/id/*` 与 `/.well-known/*` 反代到 id，其余 `/api/*` 反代到 item-api）。依赖兄弟仓库 `../drafftink-id` 与 `../drafftink-contracts`。

**以 podman 为主**：podman 的 compose 兼容层不支持 BuildKit `additional_contexts`，所以 `scripts/dev-up.sh` 先用 `podman build --build-context` 原生构建三个镜像，再 `podman compose up -d`；无需给兄弟仓库加 Dockerfile。

```bash
cp .env.example .env    # 可选：切端口 / 改种子账号 / 覆盖 L3 密钥
./scripts/dev-up.sh     # 首次构建会编译 Rust 与前端
python scripts/seed-demo.py   # 可选：写入示例知识点与 6 道题目（经真实 API，哈希由服务端生成）
# 打开 http://127.0.0.1:8088 ，用 teacher / teacher123 登录
```

停止：`podman compose down`。Docker Compose 用户也可直接 `docker compose up -d --build`（支持 `additional_contexts`）。

- 预置种子教师：`ID_SEED_USERNAME=teacher`、`ID_SEED_PASSWORD=teacher123`、`ID_SEED_SCHOOL_ID=school-1`（仅开发默认值，生产必须改）。
- 默认 L3 密钥仅限本地开发；生产必须在 `.env` 设置 32 字节 base64 的 `SHARING_L3_KEY_B64`。
- 数据持久化在 `pgdata`（题库）与 `id-data`（身份密钥环与 SQLite）两个卷；清卷会重置全部数据与历史 token。

## 登录

控制台使用真实账号密码登录：前端调用 `POST /api/id/token`（`{username,password,audience:"sharing"}`）换取短 token，再 `GET /api/id/userinfo` 显示身份与数据域（schoolId 自动取自 token scope）。会话过期会倒计时并在 401 时自动登出回到登录页；保留「粘贴 token」作为调试/卡券兜底。

```bash
export SHARING_DATABASE_URL='postgres://.../sharing'
export SHARING_ID_JWKS_URL='http://127.0.0.1:8080/.well-known/jwks.json'
export SHARING_ID_ISSUER='drafftink-id'
export SHARING_AUDIENCE='sharing'
export SHARING_L3_KEY_B64='<32 bytes base64>'
export SHARING_L3_KEY_ID='l3-2026-01'      # 必填，缺失拒绝启动
export SHARING_BIND='127.0.0.1:8081'
cargo run --release -p item-api
```

`drafftink-id` 的 `ID_ALLOWED_AUDIENCES` 必须包含 `sharing`，否则卡券签发给本产品会被拒。NC 迁移随服务启动执行；也可显式用 `NETDISK_MIGRATE` 风格的开关（见 `item-api/src/main.rs`）。

## API（要点）

| 域 | 路由 |
|---|---|
| 仓库版本 | `GET/POST /api/repos`、`GET /api/repos/{repo_id}/items`（检索）、`POST /api/repos/{repo_id}/items`（单题录题/改题）、`POST /api/repos/{repo_id}/items/import`（批量导入，单次 ≤500 题）、`GET /api/items/{stable_id}`（完整内容含选项/答案/解析）、`POST /api/repos/{repo_id}/branches`、`/tags`、`/revert`、`/merge-requests`、`POST /api/mr/{mr_id}/merge` |
| 组卷 | `GET /api/repos/{repo_id}/candidates`（候选池统计）、`POST /api/papers/diagnose`（缺口原因）、`POST /api/papers/generate`（异步任务）、`POST /api/papers/preview`（发布前卷面预览）、`POST /api/papers/refine`、`GET /api/papers/tasks/{id}`、`POST /api/papers/tasks/{id}/cancel`、`POST /api/papers`、`GET /api/papers/by-ref`、`POST /api/papers/{id}/export?edition=student\|teacher`（ODT 学生版/教师版） |
| 卡券公式 | `POST /api/capabilities`、`POST /api/formula/normalize`、`POST /api/formula/evaluate`、`POST /api/formula/slots`（OCR 占位槽定位）、`GET/POST /api/formula/assets`（已校对列表 / 人工确认入库，审核人与哈希由服务端生成）、`GET /api/formula/assets/{asset_id}` |
| 事件审计 | `GET /api/events/outbox`、`POST /api/events/ack`、`GET /api/audit`、`POST /api/reviews/{operation_id}/decide` |
| 知识点 | `GET/POST /api/knowledge/tree`、`GET /api/knowledge/subtree`、`GET /api/knowledge/ancestors` |
| L3 字段 | `POST /api/items/{stable_id}/l3` |
| 质量统计 | `POST /api/item-stats/ingest`（`grade.updated` 事件信封 + 逐题统计，按 `event_id` 幂等写 `item_stats`）、`GET /api/item-stats?schoolId=...`（含派生 `qualityScore`）、`GET /api/stats/export?schoolId=&repoId=`（产品侧直出 `.ods` 多 sheet：`item_stat` / `knowledge_mastery` / `summary`） |
| 试卷快照 | `POST /api/papers/{id}/export?format=snapshot&schoolId=...` 导出契约 `PaperSnapshot` JSON（`paperId` + `commit` + 逐题 `itemId`/题干/选项/答案/难度/知识点路径），供错题本离线导入与逐题溯源 |
| 质量统计 | `GET /api/item-stats?schoolId=...` 读取 P3 回流的 `item_stats`（正确率/区分度/使用次数/派生质量分）；控制台「质量分析 → 质量分回流」看板展示 |

## 数据模型

6 个迁移、18 张表，全开 Row Level Security：

| 迁移 | 内容 |
|---|---|
| `0001_init` | repo / item / git_blob / git_tree / git_commit / git_ref / git_reflog / merge_request / merge_conflict / formula_asset / item_stats + FTS/trgm |
| `0003_papers` | paper / capability_audit |
| `0005_outbox` | event_outbox + formula_asset 增列 |
| `0007_security` | item_l3_secret / audit_log / review_approval |
| `0009_knowledge` | knowledge_node |
| `0010_rls` | 18 张表全部 `ENABLE ROW LEVEL SECURITY` |

## ODF 验收

```bash
# 产品导出的 ODT（含公式）直接验收，不要过 LibreOffice
python scripts/verify_odf.py <file.odt> --require-math

# 存量 doc/docx/rtf 批量转 ODF（脚本明确不处理 .odt）
SOFFICE_BIN="/c/Program Files/LibreOffice/program/soffice.exe" \
  ./scripts/convert-to-odf.sh <in-dir> <out-dir>

# 脚本自测
python -m unittest discover -s scripts -p 'test_*.py'
```

`verify_odf.py` 检查 mimetype 是 ZIP 第一个且未压缩、`content.xml` 根节点、正文与 MathML 节点可提取、SHA256SUMS 一致。

## 验证

全部 release（用户规范）：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --release -- -D warnings
cargo test --workspace --release
cargo build --release
```

93 个测试：item-domain 37 / item-core 24 / item-export 11 / item-api 8 / item-search 4 / item-storage-pg 4 / item-crypto 3 / item-ports 2。

PG 集成测试需 `SHARING_TEST_DATABASE_URL`；未设置时自动跳过（CI 友好）。CI 里起 postgres service 并设该变量即可跑全量。

## Web 控制台

`web/` 是 Vue 3 + Vite + TypeScript 的管理控制台，覆盖题库管理、组卷工作台（生成/微调/发布/导出 ODT）、公式校对、知识点树、事件与审计。开发态通过 Vite 代理到 `drafftink-gateway`（`127.0.0.1:8080`），独立部署 `item-api` 时改成 8081。

```bash
cd web
npm install
npm run dev        # http://127.0.0.1:5274
npm run build      # vue-tsc --noEmit && vite build → web/dist
```

登录使用 drafftink-id 签发的 `aud=sharing` 短 token（粘贴后存 localStorage，不保存密码）；顶部可切换 schoolId 数据域。Web 产物随 tag 发布为 `drafftink-sharing-web-<version>.tar.gz`，由任意静态服务器托管即可。

## 桌面客户端（Tauri）

`desktop-tauri/` 是给老师用的桌面壳：复用 `web/` 的同一套控制台（不重写 UI），提供窗口与「服务器地址」配置。它是**独立 workspace**（核心 workspace 已 `exclude`），避免 tauri 的 FFI 依赖污染 core 零 FFI 红线。

```bash
# 需已安装 tauri-cli（cargo install tauri-cli --version '^2'）与 WebView2
cd web
npm run tauri:build        # 打包：先构建前端，再产出 MSI + NSIS setup.exe

# 或直接在桌面壳目录操作：
cd desktop-tauri
cargo tauri dev            # 开发：前端走 vite proxy
cargo tauri build          # 打包：产出 MSI + NSIS setup.exe
```

首次启动默认连 `http://127.0.0.1:8080`（本机 gateway）；教师的桌面应用顶部有「服务器地址」输入框，改成学校服务器地址（如 `http://10.0.0.5:8080`）并重启即可。也可用环境变量 `SHARING_SERVER_URL` 预设。tag 发布时安装包随其他产物一起上传。

## 多平台发布

`.github/workflows/release.yml` 仅 `v*` tag 与手动触发；日常 push 由 `ci.yml` 验证。产物分**服务端**与**客户端**两条线：

**服务端（无 GUI，需外部 PostgreSQL 与 drafftink-id，注入 `SHARING_L3_KEY_B64`）**

| 平台 | 产物 | 说明 |
|---|---|---|
| Windows x86_64 | `.zip` | 含 `item-api.exe`、`env.example`、`start.bat` |
| macOS universal | `.tar.gz` + `.pkg` | `aarch64` + `x86_64` 经 `lipo` 合成；`pkg` 安装到 `/usr/local/bin` |
| Linux x86_64 | 单二进制 `item-api` | 不做 DEB / RPM / AppImage |
| Linux | `.flatpak` | 沙箱容器（仅 `--share=network`） |
| Container | `-image.tar.gz` | OCI 镜像（`docker load` 导入） |

**客户端（Tauri 桌面应用，复用 `web/` 控制台）**

| 平台 | 产物 | 说明 |
|---|---|---|
| Windows | `.msi` + `-setup.exe` | WiX + NSIS |
| Linux | `.rpm` + `.deb` + `.AppImage` | RPM GPG 签名见下 |
| macOS | `.dmg` | Tauri bundle |

tag 发布时 workflow 汇总全部产物并生成 `SHA256SUMS`。

**容器镜像**：`Dockerfile` 用多阶段构建（`rust:1.99-slim-bookworm` 编译 → `debian:bookworm-slim` 运行，非 root 用户），需要把契约 path 依赖暂存到上下文的 `.ci-contracts/`：

```bash
./scripts/build-image.sh                 # 自动暂存 ../drafftink-contracts 并用 podman/docker 构建
IMAGE_TAG=myregistry/sharing:1.2.3 ./scripts/build-image.sh
docker load -i drafftink-sharing-<version>-image.tar.gz   # 导入 CI 导出的镜像
```

构建上下文排除见 `.dockerignore`（与 `.containerignore` 并列）；`.ci-contracts/` 由脚本临时生成、自动清理。

**启用 RPM GPG 签名**：在仓库 Settings → Secrets 添加
- `RPM_SIGNING_KEY_B64`：ASCII-armored 私钥的 base64（`base64 -w0 key.asc`）
- `RPM_SIGNING_PASSPHRASE`：私钥口令（无口令可留空）

未配置时**客户端 RPM** 仍会产出但**未签名**，构建日志给出 warning；配置后重跑即自动 `rpm --addsign`。私钥绝不写入代码或日志。

## 已知限制

- ~~异步组卷任务队列是**内存实现**~~ → 已迁移到 PostgreSQL 共享存储（`0012_paper_task.sql` + `PaperTaskStore`），多实例部署可跨实例查询与取消，§4 取消语义不变。
- ~~3075 条公式评测数据尚未入库~~ → 已入库：`crates/item-core/tests/data/formula_eval_baseline.jsonl`（3119 条，文件名沿用历史命名）。`cargo test -p item-core --test formula_eval_baseline -- --ignored --nocapture` 可复现基线：EM 47.26% / mean ED 0.0711 / ED<0.1 75.28%（命中 `PUBLISHED_BASELINE` 容差 0.01）。
- **Python/Rust 归一化口径差异**：脚本产出的 `*_norm` 对 `\mathrm{X}` 生成裸 `\mathbfX`（如 `\mathbfarcsinh`），Rust `norm_latex` 输出规范的 `\mathbf{X}`，全量 1792/3119 条有此差异。基线复现使用数据文件里预计算的 em/ed（提案已发布口径）；Rust 归一化与脚本的一致性尚未对齐，属已知限制。
