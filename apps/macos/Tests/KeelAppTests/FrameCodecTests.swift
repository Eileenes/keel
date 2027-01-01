// 二进制帧协议单元测试
// 验证 5 种帧类型编解码、半包/粘包流式重组、1 MiB 恶意帧拦截及字节序与 Rust keel-protocol 100% 一致

import Foundation
import Testing
@testable import KeelCore

@Suite("FrameCodec 二进制帧协议测试")
struct FrameCodecTests {
    @Test("全部 5 种帧类型编解码往返与精确字节序校验")
    func allFiveFrameTypesExactBytes() throws {
        // 1. RpcJson (0x01)
        let req = RpcRequest(
            id: .number(42),
            method: RpcConstants.Method.daemonPing,
            params: nil
        )
        let rpcFrame = try Frame.rpcJson(streamId: 0, value: req)
        let rpcWire = try FrameCodec.encode(rpcFrame)
        #expect(rpcWire[0] == 0x01)
        #expect(Array(rpcWire[1..<5]) == [0x00, 0x00, 0x00, 0x00])
        let decodedRpcFrame = try FrameCodec.decodeExact(rpcWire)
        #expect(decodedRpcFrame == rpcFrame)
        let decodedReq = try decodedRpcFrame.parseRpcJson(RpcRequest.self)
        #expect(decodedReq == req)

        // 2. PtyOutput (0x02)
        let outBytes = Data("\u{1b}[32mOK\u{1b}[0m\r\n".utf8)
        let outFrame = try Frame.ptyOutput(streamId: 7, data: outBytes)
        let outWire = try FrameCodec.encode(outFrame)
        #expect(outWire[0] == 0x02)
        #expect(Array(outWire[1..<5]) == [0x00, 0x00, 0x00, 0x07])
        #expect(try FrameCodec.decodeExact(outWire) == outFrame)

        // 3. PtyInput (0x03)
        let inBytes = Data("ls -la\n".utf8)
        let inFrame = try Frame.ptyInput(streamId: 0x0102_0304, data: inBytes)
        let inWire = try FrameCodec.encode(inFrame)
        #expect(inWire[0] == 0x03)
        #expect(Array(inWire[1..<5]) == [0x01, 0x02, 0x03, 0x04])
        #expect(try FrameCodec.decodeExact(inWire) == inFrame)

        // 4. PtyResize (0x04): cols=132 (0x0084), rows=48 (0x0030)
        let resizeFrame = Frame.ptyResize(streamId: 7, cols: 132, rows: 48)
        let resizeWire = try FrameCodec.encode(resizeFrame)
        #expect(Array(resizeWire) == [
            0x04,                   // FrameType::PtyResize
            0x00, 0x00, 0x00, 0x07, // streamId = 7 BE
            0x00, 0x00, 0x00, 0x04, // payloadLen = 4 BE
            0x00, 0x84,             // cols = 132 BE
            0x00, 0x30,             // rows = 48 BE
        ])
        let decodedResize = try FrameCodec.decodeExact(resizeWire)
        let size = try decodedResize.parsePtyResize()
        #expect(size.cols == 132)
        #expect(size.rows == 48)

        // 5. Heartbeat (0x05): timestampMs = 1_767_225_600_123 (0x0000_019B_76DA_A87B)
        let ts: UInt64 = 1_767_225_600_123
        let hbFrame = Frame.heartbeat(timestampMs: ts)
        let hbWire = try FrameCodec.encode(hbFrame)
        #expect(Array(hbWire) == [
            0x05,                   // FrameType::Heartbeat
            0x00, 0x00, 0x00, 0x00, // streamId = 0 BE
            0x00, 0x00, 0x00, 0x08, // payloadLen = 8 BE
            0x00, 0x00, 0x01, 0x9B, 0x76, 0xDA, 0xA8, 0x7B, // timestampMs BE
        ])
        let decodedHb = try FrameCodec.decodeExact(hbWire)
        #expect(try decodedHb.parseHeartbeat() == ts)
    }

    @Test("流式解帧器处理任意半包与粘包交错重组")
    func streamingDecoderFragmentationAndCoalescing() throws {
        var expectedFrames: [Frame] = []
        var combinedStream = Data()

        for i in 0..<200 {
            let req = RpcRequest(
                id: .number(Int64(i)),
                method: RpcConstants.Method.gitStatus,
                params: .object(["seq": .integer(Int64(i))])
            )
            let f1 = try Frame.rpcJson(streamId: 0, value: req)
            let rawBinary = Data((0..<(512 + (i * 97) % 16384)).map { UInt8(($0 + i) & 0xff) })
            let f2 = try Frame.ptyOutput(streamId: UInt32((i % 8) + 1), data: rawBinary)
            let f3 = Frame.ptyResize(streamId: UInt32((i % 8) + 1), cols: UInt16(80 + (i % 40)), rows: 40)

            for frame in [f1, f2, f3] {
                expectedFrames.append(frame)
                combinedStream.append(try FrameCodec.encode(frame))
            }
        }

        // 以极小非对称步长（例如 1、3、7、13、127 字节）喂给解帧器，强迫跨越帧头与载荷边界
        var decoder = FrameDecoder()
        var decoded: [Frame] = []
        let chunkSizes = [1, 3, 7, 13, 127, 511, 2048]
        var cursor = combinedStream.startIndex
        var step = 0

        while cursor < combinedStream.endIndex {
            let size = chunkSizes[step % chunkSizes.count]
            let end = min(cursor + size, combinedStream.endIndex)
            decoder.append(Data(combinedStream[cursor..<end]))
            decoded.append(contentsOf: try decoder.drainFrames())
            cursor = end
            step += 1
        }

        #expect(decoder.bufferedBytes == 0)
        #expect(decoded == expectedFrames)
    }

    @Test("拒绝超过 1 MiB (1_048_576 字节) 的帧载荷与恶意帧头")
    func rejectPayloadExceeding1MiB() throws {
        let maxAllowed = FrameHeader.maxPayloadLength
        #expect(maxAllowed == 1_048_576)

        // 边界值 1 MiB 合法
        let exactMaxFrame = try Frame.ptyOutput(streamId: 1, data: Data(repeating: 0x55, count: maxAllowed))
        #expect(exactMaxFrame.payload.count == maxAllowed)

        // 1 MiB + 1 在构造时被拒绝
        let oversize = maxAllowed + 1
        #expect(throws: FrameError.payloadTooLarge(size: oversize, max: maxAllowed)) {
            _ = try Frame.ptyOutput(streamId: 1, data: Data(repeating: 0xAA, count: oversize))
        }

        // 仅有 9 字节恶意帧头到达时，流式解码器立即拒绝而不等待分配缓冲
        var maliciousHeader = Data([0x02, 0x00, 0x00, 0x00, 0x01])
        var lenBE = UInt32(oversize).bigEndian
        withUnsafeBytes(of: &lenBE) { maliciousHeader.append(contentsOf: $0) }

        var decoder = FrameDecoder()
        decoder.append(maliciousHeader)
        #expect(throws: FrameError.payloadTooLarge(size: oversize, max: maxAllowed)) {
            _ = try decoder.nextFrame()
        }
        // 错误后内部缓冲已被重置
        #expect(decoder.bufferedBytes == 0)
    }

    @Test("校验非法帧类型与 PtyResize / Heartbeat 载荷长度错误")
    func invalidFrameTypeAndFixedPayloadLengths() throws {
        var badHeader = Data(repeating: 0, count: 9)
        badHeader[0] = 0xFF
        var decoder = FrameDecoder()
        decoder.append(badHeader)
        #expect(throws: FrameError.invalidFrameType(0xFF)) {
            _ = try decoder.nextFrame()
        }

        let badResize = try Frame(frameType: .ptyResize, streamId: 2, payload: Data([1, 2, 3]))
        #expect(throws: FrameError.invalidPayloadLength(expected: 4, actual: 3)) {
            _ = try badResize.parsePtyResize()
        }

        let wrongType = Frame.heartbeat(timestampMs: 123)
        #expect(throws: FrameError.unexpectedFrameType(expected: .ptyResize, actual: .heartbeat)) {
            _ = try wrongType.parsePtyResize()
        }

        let badHeartbeat = try Frame(frameType: .heartbeat, streamId: 0, payload: Data([1, 2, 3, 4]))
        #expect(throws: FrameError.invalidPayloadLength(expected: 8, actual: 4)) {
            _ = try badHeartbeat.parseHeartbeat()
        }
    }
}
