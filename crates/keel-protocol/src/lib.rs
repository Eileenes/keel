//! Keel 协议层共享库
//!
//! 本 crate 定义了 Keel 守护进程与客户端（CLI、macOS 原生端、Web UI 桥接层）
//! 之间通信所需的二进制帧协议、领域模型、JSON-RPC 2.0 接口与 ACP 协议结构。

pub mod acp;
pub mod frame;
pub mod models;
pub mod rpc;

pub use acp::*;
pub use frame::*;
pub use models::*;
pub use rpc::*;
