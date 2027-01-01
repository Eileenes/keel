// Keel UDS 单连接多路复用二进制帧编解码器
// 严格遵循 9 字节大端帧头规范（与 crates/keel-protocol/src/frame.rs 100% 字节级一致）：
// FrameType(1B) | StreamId(4B BE) | PayloadLen(4B BE) | Payload(0..=1_048_576)

import Foundation

/// 二进制帧类型标识
public enum FrameType: UInt8, Sendable, Hashable {
    /// JSON-RPC 2.0 控制信令或事件推送帧
    case rpcJson = 0x01
    /// 伪终端输出数据流（Daemon -> Client）
    case ptyOutput = 0x02
    /// 伪终端输入数据流（Client -> Daemon）
    case ptyInput = 0x03
    /// 伪终端窗口尺寸变更通知（4 字节：cols UInt16 BE + rows UInt16 BE）
    case ptyResize = 0x04
    /// 心跳保活帧（8 字节：timestamp_ms UInt64 BE）
    case heartbeat = 0x05
}

/// 二进制帧编解码错误
public enum FrameError: Error, Equatable, Sendable, LocalizedError {
    /// 收到未定义的帧类型字节
    case invalidFrameType(UInt8)
    /// 帧载荷长度超过 1 MiB 硬限制
    case payloadTooLarge(size: Int, max: Int)
    /// 特定帧类型（如 PtyResize / Heartbeat）的载荷长度不符合固定格式要求
    case invalidPayloadLength(expected: Int, actual: Int)
    /// 帧类型与解析操作不匹配
    case unexpectedFrameType(expected: FrameType, actual: FrameType)
    /// 输入缓冲区数据不完整
    case incompleteFrame(needed: Int, available: Int)
    /// JSON 编解码失败
    case invalidJson(String)

    public var errorDescription: String? {
        switch self {
        case .invalidFrameType(let byte):
            return String(format: "非法的帧类型字节: 0x%02x", byte)
        case .payloadTooLarge(let size, let max):
            return "帧载荷长度 \(size) 字节超过最大上限 \(max) 字节"
        case .invalidPayloadLength(let expected, let actual):
            return "非法的帧载荷长度: 期望 \(expected) 字节，实际 \(actual) 字节"
        case .unexpectedFrameType(let expected, let actual):
            return "帧类型不匹配: 期望 \(expected)，实际 \(actual)"
        case .incompleteFrame(let needed, let available):
            return "帧数据不完整: 需要 \(needed) 字节，当前仅有 \(available) 字节"
        case .invalidJson(let detail):
            return "JSON 编解码失败: \(detail)"
        }
    }
}

/// 固定 9 字节大端帧头结构
public struct FrameHeader: Equatable, Sendable {
    /// 帧头固定字节长度
    public static let headerLength = 9
    /// 单帧最大载荷长度上限：1 MiB（1,048,576 字节）
    public static let maxPayloadLength = 1_048_576

    public let frameType: FrameType
    public let streamId: UInt32
    public let payloadLength: UInt32

    public init(frameType: FrameType, streamId: UInt32, payloadLength: UInt32) {
        self.frameType = frameType
        self.streamId = streamId
        self.payloadLength = payloadLength
    }

    /// 编码为 9 字节大端序列
    public func encode() throws -> Data {
        let len = Int(payloadLength)
        if len > Self.maxPayloadLength {
            throw FrameError.payloadTooLarge(size: len, max: Self.maxPayloadLength)
        }
        var data = Data(capacity: Self.headerLength)
        data.append(frameType.rawValue)
        var sidBE = streamId.bigEndian
        var lenBE = payloadLength.bigEndian
        withUnsafeBytes(of: &sidBE) { data.append(contentsOf: $0) }
        withUnsafeBytes(of: &lenBE) { data.append(contentsOf: $0) }
        return data
    }

    /// 从精确 9 字节切片解码帧头，并立即校验帧类型与 1 MiB 载荷限制
    public static func decode(from bytes: ArraySlice<UInt8>) throws -> FrameHeader {
        guard bytes.count >= headerLength else {
            throw FrameError.incompleteFrame(needed: headerLength, available: bytes.count)
        }
        let base = bytes.startIndex
        let rawType = bytes[base]
        guard let frameType = FrameType(rawValue: rawType) else {
            throw FrameError.invalidFrameType(rawType)
        }
        let streamId =
            (UInt32(bytes[base + 1]) << 24)
            | (UInt32(bytes[base + 2]) << 16)
            | (UInt32(bytes[base + 3]) << 8)
            | UInt32(bytes[base + 4])
        let payloadLength =
            (UInt32(bytes[base + 5]) << 24)
            | (UInt32(bytes[base + 6]) << 16)
            | (UInt32(bytes[base + 7]) << 8)
            | UInt32(bytes[base + 8])

        let lenInt = Int(payloadLength)
        if lenInt > maxPayloadLength {
            throw FrameError.payloadTooLarge(size: lenInt, max: maxPayloadLength)
        }
        return FrameHeader(frameType: frameType, streamId: streamId, payloadLength: payloadLength)
    }

    /// 从连续 `Data` 前 9 字节解码帧头
    public static func decode(from data: Data) throws -> FrameHeader {
        guard data.count >= headerLength else {
            throw FrameError.incompleteFrame(needed: headerLength, available: data.count)
        }
        let rawType = data[data.startIndex]
        guard let frameType = FrameType(rawValue: rawType) else {
            throw FrameError.invalidFrameType(rawType)
        }
        let b1 = data[data.startIndex + 1]
        let b2 = data[data.startIndex + 2]
        let b3 = data[data.startIndex + 3]
        let b4 = data[data.startIndex + 4]
        let streamId = (UInt32(b1) << 24) | (UInt32(b2) << 16) | (UInt32(b3) << 8) | UInt32(b4)

        let p1 = data[data.startIndex + 5]
        let p2 = data[data.startIndex + 6]
        let p3 = data[data.startIndex + 7]
        let p4 = data[data.startIndex + 8]
        let payloadLength = (UInt32(p1) << 24) | (UInt32(p2) << 16) | (UInt32(p3) << 8) | UInt32(p4)

        let lenInt = Int(payloadLength)
        if lenInt > maxPayloadLength {
            throw FrameError.payloadTooLarge(size: lenInt, max: maxPayloadLength)
        }
        return FrameHeader(frameType: frameType, streamId: streamId, payloadLength: payloadLength)
    }
}

/// 完整二进制数据帧
public struct Frame: Equatable, Sendable {
    public let frameType: FrameType
    public let streamId: UInt32
    public let payload: Data

    /// 创建帧并校验 1 MiB 载荷限制
    public init(frameType: FrameType, streamId: UInt32, payload: Data) throws {
        if payload.count > FrameHeader.maxPayloadLength {
            throw FrameError.payloadTooLarge(size: payload.count, max: FrameHeader.maxPayloadLength)
        }
        self.frameType = frameType
        self.streamId = streamId
        self.payload = payload
    }

    /// 内部无拷贝快速构造（调用方需自行保证载荷长度合法）
    private init(unchecked frameType: FrameType, streamId: UInt32, payload: Data) {
        self.frameType = frameType
        self.streamId = streamId
        self.payload = payload
    }

    /// 生成对应的 9 字节帧头
    public var header: FrameHeader {
        FrameHeader(frameType: frameType, streamId: streamId, payloadLength: UInt32(payload.count))
    }

    /// 构造 JSON-RPC 控制信令帧
    public static func rpcJson<T: Encodable>(streamId: UInt32 = 0, value: T) throws -> Frame {
        do {
            let data = try JSONEncoder().encode(value)
            return try Frame(frameType: .rpcJson, streamId: streamId, payload: data)
        } catch let frameErr as FrameError {
            throw frameErr
        } catch {
            throw FrameError.invalidJson(error.localizedDescription)
        }
    }

    /// 从已有 JSON 字节构造 JSON-RPC 帧
    public static func rpcJsonRaw(streamId: UInt32 = 0, jsonData: Data) throws -> Frame {
        try Frame(frameType: .rpcJson, streamId: streamId, payload: jsonData)
    }

    /// 解析 `rpcJson` 帧载荷
    public func parseRpcJson<T: Decodable>(_ type: T.Type) throws -> T {
        guard frameType == .rpcJson else {
            throw FrameError.unexpectedFrameType(expected: .rpcJson, actual: frameType)
        }
        do {
            return try JSONDecoder().decode(T.self, from: payload)
        } catch {
            throw FrameError.invalidJson(error.localizedDescription)
        }
    }

    /// 构造伪终端输出帧（Daemon -> Client）
    public static func ptyOutput(streamId: UInt32, data: Data) throws -> Frame {
        try Frame(frameType: .ptyOutput, streamId: streamId, payload: data)
    }

    /// 构造伪终端输入帧（Client -> Daemon）
    public static func ptyInput(streamId: UInt32, data: Data) throws -> Frame {
        try Frame(frameType: .ptyInput, streamId: streamId, payload: data)
    }

    /// 构造伪终端尺寸变更帧（4 字节大端：`cols UInt16 BE + rows UInt16 BE`）
    public static func ptyResize(streamId: UInt32, cols: UInt16, rows: UInt16) -> Frame {
        var data = Data(capacity: 4)
        var colsBE = cols.bigEndian
        var rowsBE = rows.bigEndian
        withUnsafeBytes(of: &colsBE) { data.append(contentsOf: $0) }
        withUnsafeBytes(of: &rowsBE) { data.append(contentsOf: $0) }
        return Frame(unchecked: .ptyResize, streamId: streamId, payload: data)
    }

    /// 解析 `ptyResize` 帧中的 `(cols, rows)`
    public func parsePtyResize() throws -> (cols: UInt16, rows: UInt16) {
        guard frameType == .ptyResize else {
            throw FrameError.unexpectedFrameType(expected: .ptyResize, actual: frameType)
        }
        guard payload.count == 4 else {
            throw FrameError.invalidPayloadLength(expected: 4, actual: payload.count)
        }
        let s = payload.startIndex
        let cols = (UInt16(payload[s]) << 8) | UInt16(payload[s + 1])
        let rows = (UInt16(payload[s + 2]) << 8) | UInt16(payload[s + 3])
        return (cols, rows)
    }

    /// 构造心跳帧（`streamId` 固定为 0，8 字节大端 `timestampMs`）
    public static func heartbeat(timestampMs: UInt64) -> Frame {
        var data = Data(capacity: 8)
        var tsBE = timestampMs.bigEndian
        withUnsafeBytes(of: &tsBE) { data.append(contentsOf: $0) }
        return Frame(unchecked: .heartbeat, streamId: 0, payload: data)
    }

    /// 解析 `heartbeat` 帧中的毫秒级时间戳
    public func parseHeartbeat() throws -> UInt64 {
        guard frameType == .heartbeat else {
            throw FrameError.unexpectedFrameType(expected: .heartbeat, actual: frameType)
        }
        guard payload.count == 8 else {
            throw FrameError.invalidPayloadLength(expected: 8, actual: payload.count)
        }
        let s = payload.startIndex
        var value: UInt64 = 0
        for i in 0..<8 {
            value = (value << 8) | UInt64(payload[s + i])
        }
        return value
    }
}

/// 无状态帧编解码工具
public enum FrameCodec {
    /// 将单帧编码为连续二进制线缆字节（9 字节帧头 + 载荷）
    public static func encode(_ frame: Frame) throws -> Data {
        let headerBytes = try frame.header.encode()
        var out = Data(capacity: FrameHeader.headerLength + frame.payload.count)
        out.append(headerBytes)
        out.append(frame.payload)
        return out
    }

    /// 从完整切片精确解码单帧（不包含多余容错，适合同步验证）
    public static func decodeExact(_ data: Data) throws -> Frame {
        let header = try FrameHeader.decode(from: data)
        let totalLength = FrameHeader.headerLength + Int(header.payloadLength)
        guard data.count >= totalLength else {
            throw FrameError.incompleteFrame(needed: totalLength, available: data.count)
        }
        let payloadStart = data.startIndex + FrameHeader.headerLength
        let payloadEnd = data.startIndex + totalLength
        let payload = Data(data[payloadStart..<payloadEnd])
        return try Frame(frameType: header.frameType, streamId: header.streamId, payload: payload)
    }
}

/// 流式字节累积解帧器（处理 UDS 流读取中的任意粘包与半包）
public struct FrameDecoder: Sendable {
    private var buffer = Data()
    private var readOffset = 0

    public init() {}

    /// 当前尚未被消费的缓冲字节数
    public var bufferedBytes: Int {
        buffer.count - readOffset
    }

    /// 清空内部缓冲区（通常在断线重连后重置状态时调用）
    public mutating func reset() {
        buffer.removeAll(keepingCapacity: false)
        readOffset = 0
    }

    /// 追加新收到的网络/UDS 字节片段
    public mutating func append(_ chunk: Data) {
        guard !chunk.isEmpty else { return }
        if readOffset >= buffer.count {
            buffer.removeAll(keepingCapacity: true)
            readOffset = 0
        }
        buffer.append(chunk)
    }

    /// 尝试从累积缓冲中解码下一个完整帧：
    /// - 若数据不足构成完整帧，返回 `nil` 且不消耗缓冲；
    /// - 若遇到非法帧类型或超过 1 MiB 载荷限制的恶意帧头，立即抛出 `FrameError` 并丢弃损坏缓冲。
    public mutating func nextFrame() throws -> Frame? {
        let available = bufferedBytes
        guard available >= FrameHeader.headerLength else {
            return nil
        }

        let headerStart = buffer.startIndex + readOffset
        let headerEnd = headerStart + FrameHeader.headerLength
        let headerSlice = Data(buffer[headerStart..<headerEnd])
        let header: FrameHeader
        do {
            header = try FrameHeader.decode(from: headerSlice)
        } catch {
            // 协议头损坏或恶意超限，清空缓冲防止重复解析死循环
            reset()
            throw error
        }

        let payloadLen = Int(header.payloadLength)
        let totalLen = FrameHeader.headerLength + payloadLen
        guard available >= totalLen else {
            return nil
        }

        let payloadStart = headerEnd
        let payloadEnd = payloadStart + payloadLen
        let payload = payloadLen > 0 ? Data(buffer[payloadStart..<payloadEnd]) : Data()

        readOffset += totalLen
        compactIfNeeded()

        return try Frame(frameType: header.frameType, streamId: header.streamId, payload: payload)
    }

    /// 一次性尽可能多地提取所有已就绪的完整帧
    public mutating func drainFrames() throws -> [Frame] {
        var frames: [Frame] = []
        while let frame = try nextFrame() {
            frames.append(frame)
        }
        return frames
    }

    /// 均摊 O(1) 回收已读前缀空间
    private mutating func compactIfNeeded() {
        if readOffset >= buffer.count {
            buffer.removeAll(keepingCapacity: true)
            readOffset = 0
        } else if readOffset >= 65_536 && readOffset * 2 >= buffer.count {
            let remainingStart = buffer.startIndex + readOffset
            buffer = Data(buffer[remainingStart..<buffer.endIndex])
            readOffset = 0
        }
    }
}
