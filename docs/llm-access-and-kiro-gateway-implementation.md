# Kiro 网关与 StaticFlow 的边界

StaticFlow 提供公开接入说明、申请、赞助、用量页面和 HTTP 转发。
[llm-access](https://github.com/acking-you/llm-access) 是独立的 Rust 工作区。
它负责 Kiro 模型路由、审核、额度、用量记录和管理控制台。

## 请求路径

| 请求 | 处理位置 |
| --- | --- |
| `POST /v1/messages` | Kiro Messages |
| `POST /v1/responses` | `llm-access-kiro-responses` 转为同一条 Kiro 请求链 |
| `/api/cursor-gateway/v1/*` | Cursor 和 Grok Build |
| `/admin/kiro-gateway/*` | Kiro 管理面 |
| `/admin/opencode-gateway/*` | 内部审核服务 |

Kiro 也支持 `/api/kiro-gateway/v1/`、`/api/llm-gateway/v1/` 和
`/api/llm-access/v1/` 前缀。Responses 为无状态接口，客户端负责发送历史记录。
`stream: true` 时使用具名 SSE 事件。具体支持范围见
[Responses 说明](https://github.com/acking-you/llm-access/blob/main/docs/services.md#kiro-responses-api)。

## 前端与运维

- `crates/frontend/src/pages/llm_access_guide.rs` 生成协议示例。共享 HTTP
  类型在 `crates/access-contracts`，转发边界在 `crates/gateway-client`。
- Yew 管理页将操作员转到 React 控制台。密钥申请与赞助审核位于
  `/console/requests`，Kiro 共用审核密钥位于 `/console/system/runtime`。
- [架构说明](architecture.md) 列出各 crate 的职责。
  [运行手册](ops-runbook.md) 记录部署边界与恢复步骤。
  协议变更需要联动两边验证，按[子仓库集成顺序](development.md#llm-access-integration)提交。
