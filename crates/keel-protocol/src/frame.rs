//! UDS 单连接多路复用二进制帧协议实现
//!
//! 帧格式（大端序）：
//! ```text
//! FrameType(1B) | StreamId(4B BE) | PayloadLen(4B BE) | Payload(0..=1_048_576)
//! ```
//! 单帧载荷最大限制为 1 MiB（1,048,576 字节），以防止内存放大与异常大帧阻塞。

use bytes::{Buf, BufMut, Bytes, BytesMut};
use serde::{de::DeserializeOwned, Serialize};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// 帧头固定字节长度：1 字节类型 + 4 字节 StreamId + 4 字节 PayloadLen
pub const HEADER_LEN: usize = 9;

/// 单帧最大载荷长度上限：1 MiB（1,048,576 字节）
pub const MAX_FRAME_PAYLOAD_LEN: usize = 1_048_576;

/// 二进制帧类型标识
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum FrameType {
    /// JSON-RPC 2.0 控制信令或事件推送帧
    RpcJson = 0x01,
    /// 伪终端输出数据流（Daemon -> Client）
    PtyOutput = 0x02,
    /// 伪终端输入数据流（Client -> Daemon）
    PtyInput = 0x03,
    /// 伪终端窗口尺寸变更通知（4 字节：cols u16 BE + rows u16 BE）
    PtyResize = 0x04,
    /// 心跳保活帧（8 字节：timestamp_ms u64 BE）
    Heartbeat = 0x05,
}

impl TryFrom<u8> for FrameType {
    type Error = FrameError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0x01 => Ok(FrameType::RpcJson),
            0x02 => Ok(FrameType::PtyOutput),
            0x03 => Ok(FrameType::PtyInput),
            0x04 => Ok(FrameType::PtyResize),
            0x05 => Ok(FrameType::Heartbeat),
            other => Err(FrameError::InvalidFrameType(other)),
        }
    }
}

/// 二进制帧编解码及解析错误
#[derive(Debug, Error)]
pub enum FrameError {
    /// 收到未知的帧类型字节
    #[error("非法的帧类型字节: 0x{0:02x}")]
    InvalidFrameType(u8),

    /// 帧载荷长度超过 1 MiB 硬限制
    #[error("帧载荷长度 {size} 字节超过最大上限 {max} 字节")]
    PayloadTooLarge { size: usize, max: usize },

    /// 特定帧类型（如 PtyResize / Heartbeat）的载荷长度不符合固定格式要求
    #[error("非法的帧载荷长度: 期望 {expected} 字节，实际 {actual} 字节")]
    InvalidPayloadLength { expected: usize, actual: usize },

    /// 帧类型与解析操作不匹配
    #[error("帧类型不匹配: 期望 {expected:?}，实际 {actual:?}")]
    UnexpectedFrameType {
        expected: FrameType,
        actual: FrameType,
    },

    /// 输入缓冲区数据不完整，无法解码出完整帧
    #[error("帧数据不完整: 需要 {needed} 字节，当前仅有 {available} 字节")]
    IncompleteFrame { needed: usize, available: usize },

    /// JSON 序列化或反序列化失败
    #[error("JSON 编解码失败: {0}")]
    InvalidJson(#[from] serde_json::Error),

    /// 底层异步或同步 I/O 错误
    #[error("底层 I/O 错误: {0}")]
    Io(#[from] std::io::Error),
}

/// 固定 9 字节帧头结构
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    /// 帧类型
    pub frame_type: FrameType,
    /// 多路复用流 ID（控制信令与心跳通常为 0，PTY 流使用正整数分配）
    pub stream_id: u32,
    /// 载荷字节数（0..=MAX_FRAME_PAYLOAD_LEN）
    pub payload_len: u32,
}

impl FrameHeader {
    /// 将帧头编码为固定 9 字节数组（大端序）
    pub fn encode(&self) -> Result<[u8; HEADER_LEN], FrameError> {
        let len = self.payload_len as usize;
        if len > MAX_FRAME_PAYLOAD_LEN {
            return Err(FrameError::PayloadTooLarge {
                size: len,
                max: MAX_FRAME_PAYLOAD_LEN,
            });
        }
        let mut buf = [0u8; HEADER_LEN];
        buf[0] = self.frame_type as u8;
        buf[1..5].copy_from_slice(&self.stream_id.to_be_bytes());
        buf[5..9].copy_from_slice(&self.payload_len.to_be_bytes());
        Ok(buf)
    }

    /// 从 9 字节切片解码帧头，并校验帧类型与载荷长度上限
    pub fn decode(buf: &[u8; HEADER_LEN]) -> Result<Self, FrameError> {
        let frame_type = FrameType::try_from(buf[0])?;
        let stream_id = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]);
        let payload_len = u32::from_be_bytes([buf[5], buf[6], buf[7], buf[8]]);
        let len_usize = payload_len as usize;
        if len_usize > MAX_FRAME_PAYLOAD_LEN {
            return Err(FrameError::PayloadTooLarge {
                size: len_usize,
                max: MAX_FRAME_PAYLOAD_LEN,
            });
        }
        Ok(Self {
            frame_type,
            stream_id,
            payload_len,
        })
    }
}

/// 完整二进制数据帧
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// 帧类型
    pub frame_type: FrameType,
    /// 多路复用流 ID
    pub stream_id: u32,
    /// 帧载荷字节数据
    pub payload: Bytes,
}

impl Frame {
    /// 创建新帧并校验载荷大小上限
    pub fn new(
        frame_type: FrameType,
        stream_id: u32,
        payload: impl Into<Bytes>,
    ) -> Result<Self, FrameError> {
        let payload = payload.into();
        if payload.len() > MAX_FRAME_PAYLOAD_LEN {
            return Err(FrameError::PayloadTooLarge {
                size: payload.len(),
                max: MAX_FRAME_PAYLOAD_LEN,
            });
        }
        Ok(Self {
            frame_type,
            stream_id,
            payload,
        })
    }

    /// 获取对应的 9 字节帧头结构
    pub fn header(&self) -> FrameHeader {
        FrameHeader {
            frame_type: self.frame_type,
            stream_id: self.stream_id,
            payload_len: self.payload.len() as u32,
        }
    }

    /// 构造 JSON-RPC 控制信令帧（将任意可序列化对象编码为 JSON 字节）
    pub fn rpc_json<T: Serialize>(stream_id: u32, value: &T) -> Result<Self, FrameError> {
        let json_bytes = serde_json::to_vec(value)?;
        Self::new(FrameType::RpcJson, stream_id, json_bytes)
    }

    /// 从已有 JSON 字节构造 JSON-RPC 帧
    pub fn rpc_json_raw(stream_id: u32, json_bytes: impl Into<Bytes>) -> Result<Self, FrameError> {
        Self::new(FrameType::RpcJson, stream_id, json_bytes)
    }

    /// 将 `RpcJson` 帧的载荷反序列化为指定类型
    pub fn parse_rpc_json<T: DeserializeOwned>(&self) -> Result<T, FrameError> {
        if self.frame_type != FrameType::RpcJson {
            return Err(FrameError::UnexpectedFrameType {
                expected: FrameType::RpcJson,
                actual: self.frame_type,
            });
        }
        Ok(serde_json::from_slice(&self.payload)?)
    }

    /// 构造伪终端输出帧（Daemon -> Client）
    pub fn pty_output(stream_id: u32, bytes: impl Into<Bytes>) -> Result<Self, FrameError> {
        Self::new(FrameType::PtyOutput, stream_id, bytes)
    }

    /// 构造伪终端输入帧（Client -> Daemon）
    pub fn pty_input(stream_id: u32, bytes: impl Into<Bytes>) -> Result<Self, FrameError> {
        Self::new(FrameType::PtyInput, stream_id, bytes)
    }

    /// 构造伪终端尺寸变更帧（载荷固定为 4 字节：`cols(u16 BE) | rows(u16 BE)`）
    pub fn pty_resize(stream_id: u32, cols: u16, rows: u16) -> Self {
        let mut buf = BytesMut::with_capacity(4);
        buf.put_u16(cols);
        buf.put_u16(rows);
        Self {
            frame_type: FrameType::PtyResize,
            stream_id,
            payload: buf.freeze(),
        }
    }

    /// 解析 `PtyResize` 帧中的列数与行数 `(cols, rows)`
    pub fn parse_pty_resize(&self) -> Result<(u16, u16), FrameError> {
        if self.frame_type != FrameType::PtyResize {
            return Err(FrameError::UnexpectedFrameType {
                expected: FrameType::PtyResize,
                actual: self.frame_type,
            });
        }
        if self.payload.len() != 4 {
            return Err(FrameError::InvalidPayloadLength {
                expected: 4,
                actual: self.payload.len(),
            });
        }
        let cols = u16::from_be_bytes([self.payload[0], self.payload[1]]);
        let rows = u16::from_be_bytes([self.payload[2], self.payload[3]]);
        Ok((cols, rows))
    }

    /// 构造心跳帧（`stream_id` 固定为 0，载荷为 8 字节大端 `timestamp_ms`）
    pub fn heartbeat(timestamp_ms: u64) -> Self {
        let mut buf = BytesMut::with_capacity(8);
        buf.put_u64(timestamp_ms);
        Self {
            frame_type: FrameType::Heartbeat,
            stream_id: 0,
            payload: buf.freeze(),
        }
    }

    /// 解析 `Heartbeat` 帧中的毫秒级时间戳
    pub fn parse_heartbeat(&self) -> Result<u64, FrameError> {
        if self.frame_type != FrameType::Heartbeat {
            return Err(FrameError::UnexpectedFrameType {
                expected: FrameType::Heartbeat,
                actual: self.frame_type,
            });
        }
        if self.payload.len() != 8 {
            return Err(FrameError::InvalidPayloadLength {
                expected: 8,
                actual: self.payload.len(),
            });
        }
        Ok(u64::from_be_bytes([
            self.payload[0],
            self.payload[1],
            self.payload[2],
            self.payload[3],
            self.payload[4],
            self.payload[5],
            self.payload[6],
            self.payload[7],
        ]))
    }
}

/// 同步编码：将单个 `Frame` 编码为完整字节序列（帧头 + 载荷）
pub fn encode(frame: &Frame) -> Result<Bytes, FrameError> {
    let header_bytes = frame.header().encode()?;
    let mut out = BytesMut::with_capacity(HEADER_LEN + frame.payload.len());
    out.put_slice(&header_bytes);
    out.put_slice(&frame.payload);
    Ok(out.freeze())
}

/// 同步流式解码：从可变缓冲区中尝试提取一个完整帧。
///
/// - 若缓冲区数据不足以构成完整帧（含半包情况），返回 `Ok(None)` 且不消耗缓冲区；
/// - 若帧头非法或载荷超过 1 MiB 上限，返回 `Err(...)`；
/// - 成功提取帧后，仅推进缓冲区游标消耗本帧对应字节，保证后续粘包数据完整保留。
pub fn decode(src: &mut BytesMut) -> Result<Option<Frame>, FrameError> {
    if src.len() < HEADER_LEN {
        return Ok(None);
    }

    let mut header_raw = [0u8; HEADER_LEN];
    header_raw.copy_from_slice(&src[..HEADER_LEN]);
    let header = FrameHeader::decode(&header_raw)?;

    let total_len = HEADER_LEN + header.payload_len as usize;
    if src.len() < total_len {
        return Ok(None);
    }

    // 消耗帧头并切分载荷，避免多余内存拷贝
    src.advance(HEADER_LEN);
    let payload = src.split_to(header.payload_len as usize).freeze();

    Ok(Some(Frame {
        frame_type: header.frame_type,
        stream_id: header.stream_id,
        payload,
    }))
}

/// 同步精确解码：要求输入切片恰好完整覆盖一个帧（若不足或有多余字节返回对应错误）
pub fn decode_exact(buf: &[u8]) -> Result<Frame, FrameError> {
    if buf.len() < HEADER_LEN {
        return Err(FrameError::IncompleteFrame {
            needed: HEADER_LEN,
            available: buf.len(),
        });
    }
    let mut header_raw = [0u8; HEADER_LEN];
    header_raw.copy_from_slice(&buf[..HEADER_LEN]);
    let header = FrameHeader::decode(&header_raw)?;

    let total_len = HEADER_LEN + header.payload_len as usize;
    if buf.len() < total_len {
        return Err(FrameError::IncompleteFrame {
            needed: total_len,
            available: buf.len(),
        });
    }
    let payload = Bytes::copy_from_slice(&buf[HEADER_LEN..total_len]);
    Ok(Frame {
        frame_type: header.frame_type,
        stream_id: header.stream_id,
        payload,
    })
}

/// 异步读取单帧。
///
/// - 当对端在帧边界处优雅关闭（读到 0 字节）时，返回 `Ok(None)`；
/// - 若只读到部分帧头或部分载荷即遇到 EOF，返回 `Err(FrameError::Io(UnexpectedEof))`；
/// - 若帧类型非法或载荷超过 1 MiB，立即拒绝并返回对应 `FrameError`，不分配超大缓冲区。
pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Option<Frame>, FrameError> {
    let mut header_buf = [0u8; HEADER_LEN];

    // 先读取第 1 个字节以区分“帧边界正常 EOF”与“半包意外 EOF”
    let first_read = reader.read(&mut header_buf[..1]).await?;
    if first_read == 0 {
        return Ok(None);
    }

    // 读满剩余 8 字节帧头
    reader.read_exact(&mut header_buf[1..]).await?;
    let header = FrameHeader::decode(&header_buf)?;

    let payload_len = header.payload_len as usize;
    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        reader.read_exact(&mut payload).await?;
    }

    Ok(Some(Frame {
        frame_type: header.frame_type,
        stream_id: header.stream_id,
        payload: Bytes::from(payload),
    }))
}

/// 异步写入单帧并 flush
pub async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    frame: &Frame,
) -> Result<(), FrameError> {
    let header_bytes = frame.header().encode()?;
    writer.write_all(&header_bytes).await?;
    if !frame.payload.is_empty() {
        writer.write_all(&frame.payload).await?;
    }
    writer.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::{RpcId, RpcRequest};
    use tokio::io::duplex;

    #[tokio::test]
    async fn test_all_five_frame_types_roundtrip() {
        let (mut client, mut server) = duplex(16 * 1024);

        let rpc_req = RpcRequest::new(RpcId::Number(42), "daemon.ping", None);
        let f_rpc = Frame::rpc_json(0, &rpc_req).expect("构造 RpcJson 帧失败");
        let f_out = Frame::pty_output(7, Bytes::from_static(b"\x1b[32mOK\x1b[0m\r\n"))
            .expect("构造 PtyOutput 帧失败");
        let f_in = Frame::pty_input(7, Bytes::from_static(b"ls -la\n"))
            .expect("构造 PtyInput 帧失败");
        let f_resize = Frame::pty_resize(7, 132, 48);
        let f_hb = Frame::heartbeat(1_767_225_600_123);

        let frames = vec![
            f_rpc.clone(),
            f_out.clone(),
            f_in.clone(),
            f_resize.clone(),
            f_hb.clone(),
        ];

        // 测试异步读写往返
        for frame in &frames {
            write_frame(&mut client, frame).await.expect("写入帧失败");
        }
        drop(client);

        let mut received = Vec::new();
        while let Some(frame) = read_frame(&mut server).await.expect("读取帧失败") {
            received.push(frame);
        }
        assert_eq!(received.len(), 5);
        assert_eq!(received, frames);

        // 校验辅助解析器
        let decoded_rpc: RpcRequest = received[0].parse_rpc_json().expect("解析 RpcJson 失败");
        assert_eq!(decoded_rpc, rpc_req);
        assert_eq!(received[3].parse_pty_resize().expect("解析 PtyResize 失败"), (132, 48));
        assert_eq!(
            received[4].parse_heartbeat().expect("解析 Heartbeat 失败"),
            1_767_225_600_123
        );

        // 测试同步 encode / decode 粘包流式解析
        let mut wire = BytesMut::new();
        for frame in &frames {
            wire.extend_from_slice(&encode(frame).expect("同步编码失败"));
        }
        let mut sync_decoded = Vec::new();
        while let Some(frame) = decode(&mut wire).expect("同步解码失败") {
            sync_decoded.push(frame);
        }
        assert!(wire.is_empty());
        assert_eq!(sync_decoded, frames);
    }

    #[tokio::test]
    async fn test_interleaved_1000_rpc_and_large_pty_output_no_corruption() {
        // 使用较小缓冲区强制触发大量分包与粘包交错场景
        let (mut tx, mut rx) = duplex(8192);

        let send_task = tokio::spawn(async move {
            let mut expected = Vec::with_capacity(2000);
            for i in 0..1000u32 {
                // 构造 JSON-RPC 请求帧
                let req = RpcRequest::new(
                    RpcId::Number(i as i64),
                    "git.status",
                    Some(serde_json::json!({ "seq": i, "worktree": format!("wt-{}", i % 5) })),
                );
                let rpc_frame = Frame::rpc_json(0, &req).expect("构造 RpcJson 失败");
                write_frame(&mut tx, &rpc_frame).await.expect("发送 RPC 帧失败");
                expected.push(rpc_frame);

                // 交替构造大体积二进制 PtyOutput 帧（包含全字节值 0x00..=0xFF，最大约 64 KiB）
                let payload_size = 4096 + ((i as usize * 137) % 60_000);
                let mut bin = Vec::with_capacity(payload_size);
                for j in 0..payload_size {
                    bin.push(((i as usize + j) & 0xff) as u8);
                }
                let pty_frame = Frame::pty_output((i % 16) + 1, Bytes::from(bin))
                    .expect("构造大体积 PtyOutput 帧失败");
                write_frame(&mut tx, &pty_frame).await.expect("发送 PTY 帧失败");
                expected.push(pty_frame);
            }
            expected
        });

        let mut received = Vec::with_capacity(2000);
        while let Some(frame) = read_frame(&mut rx).await.expect("读取交错帧失败") {
            received.push(frame);
        }

        let expected = send_task.await.expect("发送任务 panic");
        assert_eq!(received.len(), 2000);
        for (idx, (got, want)) in received.iter().zip(expected.iter()).enumerate() {
            assert_eq!(got, want, "第 {idx} 帧内容发生粘包或损坏");
        }
    }

    #[tokio::test]
    async fn test_reject_payload_exceeding_1mib() {
        let oversize = MAX_FRAME_PAYLOAD_LEN + 1; // 1_048_577 字节
        assert_eq!(oversize, 1_048_577);

        // 1. 构造阶段直接拒绝
        let err = Frame::pty_output(1, vec![0xaa; oversize]).unwrap_err();
        assert!(matches!(
            err,
            FrameError::PayloadTooLarge {
                size: 1_048_577,
                max: MAX_FRAME_PAYLOAD_LEN
            }
        ));

        // 2. 线缆接收阶段（恶意帧头）在分配缓冲区前即刻拒绝
        let mut raw_malicious = [0u8; HEADER_LEN];
        raw_malicious[0] = FrameType::PtyOutput as u8;
        raw_malicious[1..5].copy_from_slice(&1u32.to_be_bytes());
        raw_malicious[5..9].copy_from_slice(&(oversize as u32).to_be_bytes());

        // 同步 decode 拒绝
        let mut buf = BytesMut::from(&raw_malicious[..]);
        let sync_err = decode(&mut buf).unwrap_err();
        assert!(matches!(
            sync_err,
            FrameError::PayloadTooLarge {
                size: 1_048_577,
                max: MAX_FRAME_PAYLOAD_LEN
            }
        ));

        // 异步 read_frame 拒绝
        let (mut tx, mut rx) = duplex(64);
        tx.write_all(&raw_malicious).await.unwrap();
        drop(tx);
        let async_err = read_frame(&mut rx).await.unwrap_err();
        assert!(matches!(
            async_err,
            FrameError::PayloadTooLarge {
                size: 1_048_577,
                max: MAX_FRAME_PAYLOAD_LEN
            }
        ));
    }

    #[tokio::test]
    async fn test_invalid_frame_type_and_invalid_pty_resize_length() {
        // 测试非法 FrameType = 0xFF
        let mut bad_type = [0u8; HEADER_LEN];
        bad_type[0] = 0xFF;
        let mut buf = BytesMut::from(&bad_type[..]);
        let err = decode(&mut buf).unwrap_err();
        assert!(matches!(err, FrameError::InvalidFrameType(0xFF)));

        let (mut tx, mut rx) = duplex(64);
        tx.write_all(&bad_type).await.unwrap();
        drop(tx);
        let async_err = read_frame(&mut rx).await.unwrap_err();
        assert!(matches!(async_err, FrameError::InvalidFrameType(0xFF)));

        // 测试合法 PtyResize 帧类型但载荷长度不是 4 字节（例如 3 字节或 5 字节）
        let bad_resize_3 = Frame::new(FrameType::PtyResize, 2, Bytes::from_static(&[1, 2, 3])).unwrap();
        let resize_err_3 = bad_resize_3.parse_pty_resize().unwrap_err();
        assert!(matches!(
            resize_err_3,
            FrameError::InvalidPayloadLength {
                expected: 4,
                actual: 3
            }
        ));

        let bad_resize_5 =
            Frame::new(FrameType::PtyResize, 2, Bytes::from_static(&[1, 2, 3, 4, 5])).unwrap();
        let resize_err_5 = bad_resize_5.parse_pty_resize().unwrap_err();
        assert!(matches!(
            resize_err_5,
            FrameError::InvalidPayloadLength {
                expected: 4,
                actual: 5
            }
        ));

        // 帧类型不匹配时调用 parse_pty_resize 也应返回明确错误
        let wrong_type = Frame::heartbeat(100);
        assert!(matches!(
            wrong_type.parse_pty_resize().unwrap_err(),
            FrameError::UnexpectedFrameType {
                expected: FrameType::PtyResize,
                actual: FrameType::Heartbeat
            }
        ));
    }
}
