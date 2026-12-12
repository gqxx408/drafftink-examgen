# drafftink-sharing 项目长期约定

- 架构：六边形分层 ports → domain → core → storage-pg / api；core 零 FFI、零具体 I/O，时间由 Clock 注入。
- 契约：复用 `../drafftink-contracts`（DTO / 事件 / `norm_latex` / 错误载荷），不自造 wire 结构。
- 身份：只验签，aud 固定 `sharing`；JWKS 按 kid 缓存；`ContractError::validate_at` 是 exp/aud/iss 唯一口径。
- 版本：内容寻址 SHA-256 + Canonical JSON；结构化题目用字段级三方合并，冲突 JSON Pointer 显式化，禁止静默覆盖。
- 错误码：`E_ITEM_*` 只增不改，程序按 code 分支，消息不得含密钥 / 凭据 / 连接串。
- 验证：一律 release —— `cargo clippy --workspace --all-targets --release -- -D warnings`、`cargo test --workspace --release`、`cargo build --release`。
- 文档格式：ODF（.odt）归档、公式 MathML；公式资产必须人工校对（`reviewed_by`），OCR 占位禁止入库。
