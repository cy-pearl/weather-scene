import AppKit
import Metal
import MetalKit
import CFrostveil

private struct ViewportUniforms {
    var viewportSize: SIMD2<Float>
    var opacity: Float
    var pad: Float = 0
}

/// Drives per-display simulation stepping and Metal instanced rendering for Snow & Rain modes.
final class MetalRenderer: NSObject, MTKViewDelegate {
    private let device: MTLDevice
    private let commandQueue: MTLCommandQueue
    private let particlePipeline: MTLRenderPipelineState
    private let driftPipeline: MTLRenderPipelineState
    private let rainStreakPipeline: MTLRenderPipelineState
    private let wetTrackPipeline: MTLRenderPipelineState
    private let waterDropPipeline: MTLRenderPipelineState

    private var particleBuffer: MTLBuffer?
    private var driftBuffer: MTLBuffer?
    private var rainStreakBuffer: MTLBuffer?
    private var wetTrackBuffer: MTLBuffer?
    private var waterDropBuffer: MTLBuffer?

    private weak var screen: NSScreen?
    private let tracker = WindowTracker()
    private let world: SnowWorldBridge

    private var lastFrameTime: CFTimeInterval = CACurrentMediaTime()
    private var lastWindowPollTime: CFTimeInterval = 0
    private let windowPollInterval: CFTimeInterval = 1.0 / 24.0

    private var currentConfig: FvConfig

    init?(mtkView: MTKView, screen: NSScreen, config: FvConfig) {
        guard
            let device = mtkView.device ?? MTLCreateSystemDefaultDevice(),
            let queue = device.makeCommandQueue()
        else {
            return nil
        }

        self.device = device
        self.commandQueue = queue
        self.screen = screen
        self.currentConfig = config
        self.world = SnowWorldBridge(
            width: screen.frame.width,
            height: screen.frame.height,
            config: config
        )

        guard let library = Self.loadShaderLibrary(device: device) else {
            return nil
        }

        do {
            self.particlePipeline = try Self.makePipeline(
                device: device,
                library: library,
                vertexName: "particleVertex",
                fragmentName: "particleFragment",
                pixelFormat: mtkView.colorPixelFormat
            )
            self.driftPipeline = try Self.makePipeline(
                device: device,
                library: library,
                vertexName: "driftVertex",
                fragmentName: "driftFragment",
                pixelFormat: mtkView.colorPixelFormat
            )
            self.rainStreakPipeline = try Self.makePipeline(
                device: device,
                library: library,
                vertexName: "rainStreakVertex",
                fragmentName: "rainStreakFragment",
                pixelFormat: mtkView.colorPixelFormat
            )
            self.wetTrackPipeline = try Self.makePipeline(
                device: device,
                library: library,
                vertexName: "wetTrackVertex",
                fragmentName: "wetTrackFragment",
                pixelFormat: mtkView.colorPixelFormat
            )
            self.waterDropPipeline = try Self.makePipeline(
                device: device,
                library: library,
                vertexName: "waterDropVertex",
                fragmentName: "waterDropFragment",
                pixelFormat: mtkView.colorPixelFormat
            )
        } catch {
            NSLog("Frostveil Metal pipeline error: %@", "\(error)")
            return nil
        }

        super.init()
        mtkView.device = device
        mtkView.clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
        mtkView.layer?.isOpaque = false
        mtkView.delegate = self
    }

    private static func loadShaderLibrary(device: MTLDevice) -> MTLLibrary? {
        if let defaultLib = device.makeDefaultLibrary() {
            return defaultLib
        }
        if let metallibURL = Bundle.main.url(forResource: "default", withExtension: "metallib"),
           let lib = try? device.makeLibrary(URL: metallibURL) {
            return lib
        }
        if let url = Bundle.main.url(forResource: "Shaders", withExtension: "metal"),
           let source = try? String(contentsOf: url, encoding: .utf8),
           let lib = try? device.makeLibrary(source: source, options: nil) {
            return lib
        }
        guard
            let url = Bundle.module.url(forResource: "Shaders", withExtension: "metal"),
            let source = try? String(contentsOf: url, encoding: .utf8)
        else {
            return nil
        }
        return try? device.makeLibrary(source: source, options: nil)
    }

    private static func makePipeline(
        device: MTLDevice,
        library: MTLLibrary,
        vertexName: String,
        fragmentName: String,
        pixelFormat: MTLPixelFormat
    ) throws -> MTLRenderPipelineState {
        let desc = MTLRenderPipelineDescriptor()
        desc.vertexFunction = library.makeFunction(name: vertexName)
        desc.fragmentFunction = library.makeFunction(name: fragmentName)
        desc.colorAttachments[0].pixelFormat = pixelFormat
        desc.colorAttachments[0].isBlendingEnabled = true
        desc.colorAttachments[0].rgbBlendOperation = .add
        desc.colorAttachments[0].alphaBlendOperation = .add
        desc.colorAttachments[0].sourceRGBBlendFactor = .one
        desc.colorAttachments[0].destinationRGBBlendFactor = .oneMinusSourceAlpha
        desc.colorAttachments[0].sourceAlphaBlendFactor = .one
        desc.colorAttachments[0].destinationAlphaBlendFactor = .oneMinusSourceAlpha
        return try device.makeRenderPipelineState(descriptor: desc)
    }

    func updateConfig(_ config: FvConfig) {
        currentConfig = config
        world.updateConfig(config)
    }

    func setPaused(_ paused: Bool) {
        world.setPaused(paused)
        if !paused {
            lastFrameTime = CACurrentMediaTime()
        }
    }

    func clearSnow() {
        world.clearSnow()
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
        let scale = max(view.window?.backingScaleFactor ?? 1.0, 1.0)
        world.resize(width: size.width / scale, height: size.height / scale)
    }

    func draw(in view: MTKView) {
        let now = CACurrentMediaTime()
        let dt = Float(min(max(now - lastFrameTime, 1.0 / 240.0), 0.05))
        lastFrameTime = now

        if let screen = screen {
            let cursor = tracker.localCursor(for: screen)
            world.setCursor(x: cursor.x, y: cursor.y, active: cursor.active)

            if now - lastWindowPollTime >= windowPollInterval {
                let pollDt = lastWindowPollTime == 0 ? dt : Float(now - lastWindowPollTime)
                lastWindowPollTime = now
                let surfaces = tracker.captureSurfaces(for: screen)
                world.syncSurfaces(surfaces, dt: pollDt)
            }
        }

        world.step(dt: dt)

        guard
            let renderPass = view.currentRenderPassDescriptor,
            let drawable = view.currentDrawable,
            let commandBuffer = commandQueue.makeCommandBuffer(),
            let encoder = commandBuffer.makeRenderCommandEncoder(descriptor: renderPass)
        else {
            return
        }

        let logicalSize = view.bounds.size
        var uniforms = ViewportUniforms(
            viewportSize: SIMD2<Float>(Float(logicalSize.width), Float(logicalSize.height)),
            opacity: currentConfig.opacity
        )

        if currentConfig.mode == FV_WEATHER_RAIN.rawValue {
            // 1. Falling angled rain streaks
            world.withRainStreaks { streaks in
                guard !streaks.isEmpty, let baseAddress = streaks.baseAddress else { return }
                let byteLength = streaks.count * MemoryLayout<FvRainStreak>.stride
                ensureBuffer(&rainStreakBuffer, minBytes: byteLength)
                if let buf = rainStreakBuffer {
                    memcpy(buf.contents(), baseAddress, byteLength)
                    encoder.setRenderPipelineState(rainStreakPipeline)
                    encoder.setVertexBuffer(buf, offset: 0, index: 0)
                    encoder.setVertexBytes(&uniforms, length: MemoryLayout<ViewportUniforms>.stride, index: 1)
                    encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: streaks.count)
                }
            }

            // 2. Continuous capillary wet tracks on window panes
            world.withWetTracks { tracks in
                guard !tracks.isEmpty, let baseAddress = tracks.baseAddress else { return }
                let byteLength = tracks.count * MemoryLayout<FvWetTrackSegment>.stride
                ensureBuffer(&wetTrackBuffer, minBytes: byteLength)
                if let buf = wetTrackBuffer {
                    memcpy(buf.contents(), baseAddress, byteLength)
                    encoder.setRenderPipelineState(wetTrackPipeline)
                    encoder.setVertexBuffer(buf, offset: 0, index: 0)
                    encoder.setVertexBytes(&uniforms, length: MemoryLayout<ViewportUniforms>.stride, index: 1)
                    encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: tracks.count)
                }
            }

            // 3. Optical window-clinging water beads, hanging bezel drops, and splashes
            world.withWaterDrops { drops in
                guard !drops.isEmpty, let baseAddress = drops.baseAddress else { return }
                let byteLength = drops.count * MemoryLayout<FvWaterDrop>.stride
                ensureBuffer(&waterDropBuffer, minBytes: byteLength)
                if let buf = waterDropBuffer {
                    memcpy(buf.contents(), baseAddress, byteLength)
                    encoder.setRenderPipelineState(waterDropPipeline)
                    encoder.setVertexBuffer(buf, offset: 0, index: 0)
                    encoder.setVertexBytes(&uniforms, length: MemoryLayout<ViewportUniforms>.stride, index: 1)
                    encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: drops.count)
                }
            }
        } else {
            // 1. Snow drifts on windows, Dock, and ground
            world.withDrifts { drifts in
                guard !drifts.isEmpty, let baseAddress = drifts.baseAddress else { return }
                let byteLength = drifts.count * MemoryLayout<FvDriftColumn>.stride
                ensureBuffer(&driftBuffer, minBytes: byteLength)
                if let buf = driftBuffer {
                    memcpy(buf.contents(), baseAddress, byteLength)
                    encoder.setRenderPipelineState(driftPipeline)
                    encoder.setVertexBuffer(buf, offset: 0, index: 0)
                    encoder.setVertexBytes(&uniforms, length: MemoryLayout<ViewportUniforms>.stride, index: 1)
                    encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: drifts.count)
                }
            }

            // 2. Falling flakes, cursor spray, and falling window chunks
            world.withParticles { particles in
                guard !particles.isEmpty, let baseAddress = particles.baseAddress else { return }
                let byteLength = particles.count * MemoryLayout<FvParticleInstance>.stride
                ensureBuffer(&particleBuffer, minBytes: byteLength)
                if let buf = particleBuffer {
                    memcpy(buf.contents(), baseAddress, byteLength)
                    encoder.setRenderPipelineState(particlePipeline)
                    encoder.setVertexBuffer(buf, offset: 0, index: 0)
                    encoder.setVertexBytes(&uniforms, length: MemoryLayout<ViewportUniforms>.stride, index: 1)
                    encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: particles.count)
                }
            }
        }

        encoder.endEncoding()
        commandBuffer.present(drawable)
        commandBuffer.commit()
    }

    private func ensureBuffer(_ slot: inout MTLBuffer?, minBytes: Int) {
        if let existing = slot, existing.length >= minBytes {
            return
        }
        let capacity = max(minBytes, 4096) * 2
        slot = device.makeBuffer(length: capacity, options: .storageModeShared)
    }
}
