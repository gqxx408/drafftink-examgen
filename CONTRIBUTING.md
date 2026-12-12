# 参与贡献（drafftink-sharing）

提交 PR 前请先读完本文。本项目是校本题库与组卷服务，涉及学生数据与长期归档格式，红线较多。

## 架构红线

```
item-ports（零 I/O） → item-domain（纯函数） → item-core（编排）
                                                   ↓
                            item-storage-pg / item-api（唯一组装层）
```

- `item-core` 零 FFI、零具体存储 / 网络实现；**时间由 `Clock` 注入**，不直接取 `Utc::now()`。
- `item-domain` 所有算法是纯函数：时间、祖先图、候选池由调用方注入，保证跨端口径一致。
- `item-search` 只构造检索表达式；输入**永远参数绑定**，绝不拼进 SQL 文本。
- `item-storage-pg` 所有 SQL 显式带 `school_id`；写 ref 用事务 + `FOR UPDATE CAS`。
- 契约复用 `drafftink-contracts` 的 DTO / 事件 / 错误载荷 / `norm_latex`，**不自造 wire 结构**。

## 数据与隐私红线

1. **内容寻址**：Blob 哈希 = SHA-256(Canonical JSON)；Canonical JSON 规则改动必须同步全端并重算哈希。
2. **三方合并**：冲突以 JSON Pointer 显式化，**禁止 LWW 静默覆盖**——教师改了题却看不见是信任崩塌的起点。
3. **事件脱敏**：`event_outbox` 正文只放 ID 与哈希；成绩、评语、公式全文、学生个人信息一律不进事件正文。
4. **L3 字段**：`item-crypto` 用 AES-256-GCM，每次新 nonce，AAD 绑定 `school_id/stable_id/key_id`；密钥只从环境变量来，不落库、不进事件。
5. **公式真值**：OCR 只产 `$$?$$` 占位（FormulaSlot）；人工确认后才生成 FormulaAsset 并写 `reviewed_by`。
6. **ODF**：公式以 MathML 写进 `content.xml`；未识别的 LaTeX 命令原样保留为 `<mi>`，绝不静默丢弃。
7. **错误信息**：`E_ITEM_*` 稳定码只增不改；消息不得出现密钥、凭据、完整连接串。

## LibreOffice 边界（实测）

LibreOffice 重存 ODT 会**丢弃 MathML 公式**（内联 `<math:math>`、ODF 公式对象、自造最小 ODT 三种写法均实测丢失）。因此：

- `convert-to-odf.sh` 只处理 doc/docx/rtf，**不再处理 .odt**；
- 产品导出的 `.odt` 直接归档，用 `verify_odf.py --require-math` 验收；
- 不要"顺手用 LibreOffice 重存一遍"产品导出件。

## 开发环境

- Rust 1.90+，带 rustfmt / clippy。
- PostgreSQL 16（集成测试可选）；本机可用 Docker 容器，测试库独立命名（如 `sharing_test`）。
- LibreOffice（仅存量转换脚本需要，非构建依赖）。
- Python 3（ODF 验收脚本）。

## 验证（全部 release）

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --release -- -D warnings
cargo test --workspace --release
cargo build --release
python -m unittest discover -s scripts -p 'test_*.py'
```

PG 集成测试：

```bash
export SHARING_TEST_DATABASE_URL='postgres://.../sharing_test'
cargo test --workspace --release
```

未设置该变量时 PG 测试打印 SKIP，不影响常规验证。

## 提交规范

- 一个 PR 只做一件事：算法改动、迁移、API、文档分开提。
- 新增 DTO 字段必须同时更新契约 crate 与 TS 生成物（如适用）。
- 新增稳定错误码在 `item-ports/src/error.rs` 登记，只增不改。
- 新增数据库迁移用下一个序号文件，不修改已发布的迁移。
- 提交信息说清"为什么"，不只是"改了什么"。

## 设计文档

- 详细设计：[`校本题库与组卷技术设计-Git式版本管理.md`](校本题库与组卷技术设计-Git式版本管理.md)
- 产品线四维度总览：[`../docs/产品线四维度总览.md`](../docs/产品线四维度总览.md)
- 统一契约：[`../drafftink-contracts/README.md`](../drafftink-contracts/README.md)
