import AppKit
import CFrostveil

/// Application delegate owning the menu bar icon, 4-tier weather intensity presets,
/// fine-tuning sliders, screen overlays, and macOS power/sleep lifecycle hooks.
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var statusItem: NSStatusItem!
    private var overlays: [OverlayScreenController] = []

    private var snowModeItem: NSMenuItem?
    private var rainModeItem: NSMenuItem?
    private var presetItems: [NSMenuItem] = []
    private var windModeItems: [NSMenuItem] = []
    private var intensitySlider: NSSlider?
    private var windSlider: NSSlider?
    private var clearItem: NSMenuItem?

    private var config = fv_config_default()
    private var activePreset: UInt32 = FV_INTENSITY_MODERATE.rawValue
    private var showInScreenshots = false
    private var showOverFullScreen = true
    private var userPaused = false
    private var systemSuspended = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)
        setupMenuBar()
        rebuildOverlays()
        registerLifecycleObservers()
    }

    func applicationWillTerminate(_ notification: Notification) {
        overlays.forEach { $0.close() }
        overlays.removeAll()
    }

    private func setupMenuBar() {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        updateStatusIcon()

        let menu = NSMenu()
        menu.autoenablesItems = false

        // Weather Mode Selector
        let snowItem = makeToggleItem("Mode: Snow", state: config.mode == FV_WEATHER_SNOW.rawValue, action: #selector(selectSnowMode))
        let rainItem = makeToggleItem("Mode: Rain (Window Cling)", state: config.mode == FV_WEATHER_RAIN.rawValue, action: #selector(selectRainMode))
        self.snowModeItem = snowItem
        self.rainModeItem = rainItem
        menu.addItem(snowItem)
        menu.addItem(rainItem)

        menu.addItem(.separator())

        // 4-Tier Meteorological Intensity Presets (Light / Moderate / Heavy / Storm)
        let presets: [(UInt32, String)] = [
            (FV_INTENSITY_LIGHT.rawValue, "Light"),
            (FV_INTENSITY_MODERATE.rawValue, "Moderate"),
            (FV_INTENSITY_HEAVY.rawValue, "Heavy"),
            (FV_INTENSITY_STORM.rawValue, "Storm"),
        ]
        presetItems = presets.map { (tag, title) in
            let item = makeToggleItem(title, state: activePreset == tag, action: #selector(selectIntensityPreset(_:)))
            item.tag = Int(tag)
            menu.addItem(item)
            return item
        }
        refreshPresetTitles()

        menu.addItem(.separator())

        // Free Wind Direction Presets (Left / Calm / Right / Random)
        let windModes: [(UInt32, String)] = [
            (FV_WIND_LEFT.rawValue, "Wind: Blow Left ←"),
            (FV_WIND_CALM.rawValue, "Wind: Calm ↓"),
            (FV_WIND_RIGHT.rawValue, "Wind: Blow Right →"),
            (FV_WIND_RANDOM.rawValue, "Wind: Random Swirl ⟳"),
        ]
        windModeItems = windModes.map { (tag, title) in
            let item = makeToggleItem(title, state: config.wind_mode == tag, action: #selector(selectWindMode(_:)))
            item.tag = Int(tag)
            menu.addItem(item)
            return item
        }

        menu.addItem(.separator())

        let (intensityItem, iSlider) = makeSliderItem(
            title: "Intensity",
            value: Double(config.intensity),
            min: 0.0,
            max: 1.0,
            action: #selector(onIntensityChanged(_:))
        )
        self.intensitySlider = iSlider
        menu.addItem(intensityItem)

        let (windItem, wSlider) = makeSliderItem(
            title: "Wind (Left ← 0 → Right)",
            value: Double(config.wind),
            min: -1.0,
            max: 1.0,
            action: #selector(onWindChanged(_:))
        )
        self.windSlider = wSlider
        menu.addItem(windItem)

        let (opacityItem, _) = makeSliderItem(
            title: "Opacity",
            value: Double(config.opacity),
            min: 0.2,
            max: 1.0,
            action: #selector(onOpacityChanged(_:))
        )
        menu.addItem(opacityItem)

        menu.addItem(.separator())

        menu.addItem(makeToggleItem("Windows", state: config.accumulate_windows, action: #selector(toggleAccumulateWindows(_:))))
        menu.addItem(makeToggleItem("Dock", state: config.accumulate_dock, action: #selector(toggleAccumulateDock(_:))))
        menu.addItem(makeToggleItem("Ground", state: config.accumulate_ground, action: #selector(toggleAccumulateGround(_:))))
        menu.addItem(makeToggleItem("Melt / Evaporate", state: config.melt_enabled, action: #selector(toggleMeltSnow(_:))))

        menu.addItem(.separator())

        menu.addItem(makeToggleItem("Show in Screenshots", state: showInScreenshots, action: #selector(toggleShowInScreenshots(_:))))
        menu.addItem(makeToggleItem("Show over Full Screen", state: showOverFullScreen, action: #selector(toggleShowOverFullScreen(_:))))
        menu.addItem(makeToggleItem("Pause", state: userPaused, action: #selector(togglePause(_:))))

        menu.addItem(.separator())

        let clear = NSMenuItem(title: "Clear Snow", action: #selector(onClearSnow), keyEquivalent: "k")
        clear.target = self
        self.clearItem = clear
        menu.addItem(clear)

        let quitItem = NSMenuItem(title: "Quit Weather Scene", action: #selector(onQuit), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)

        statusItem.menu = menu
    }

    private func refreshPresetTitles() {
        let isRain = config.mode == FV_WEATHER_RAIN.rawValue
        let titles = isRain
            ? ["Light Rain (小雨)", "Moderate Rain (中雨)", "Heavy Rain (大雨)", "Storm (暴雨)"]
            : ["Light Snow (小雪)", "Moderate Snow (中雪)", "Heavy Snow (大雪)", "Blizzard (暴雪)"]
        for (idx, item) in presetItems.enumerated() where idx < titles.count {
            item.title = titles[idx]
            item.state = (UInt32(item.tag) == activePreset) ? .on : .off
        }
    }

    private func refreshWindModeStates() {
        for item in windModeItems {
            item.state = (UInt32(item.tag) == config.wind_mode) ? .on : .off
        }
    }

    private func updateStatusIcon() {
        guard let button = statusItem?.button else { return }
        let symbol = (config.mode == FV_WEATHER_RAIN.rawValue) ? "cloud.rain" : "snowflake"
        button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: "Weather Scene")
        button.toolTip = (config.mode == FV_WEATHER_RAIN.rawValue) ? "Weather Scene · Rain" : "Weather Scene · Snow"
    }

    private func makeToggleItem(_ title: String, state: Bool, action: Selector) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
        item.target = self
        item.state = state ? .on : .off
        return item
    }

    private func makeSliderItem(
        title: String,
        value: Double,
        min: Double,
        max: Double,
        action: Selector
    ) -> (NSMenuItem, NSSlider) {
        let container = NSView(frame: NSRect(x: 0, y: 0, width: 220, height: 42))
        let label = NSTextField(labelWithString: title)
        label.font = NSFont.systemFont(ofSize: 12, weight: .medium)
        label.textColor = .secondaryLabelColor
        label.frame = NSRect(x: 16, y: 22, width: 188, height: 16)

        let slider = NSSlider(value: value, minValue: min, maxValue: max, target: self, action: action)
        slider.isContinuous = true
        slider.frame = NSRect(x: 14, y: 4, width: 192, height: 18)

        container.addSubview(label)
        container.addSubview(slider)

        let item = NSMenuItem()
        item.view = container
        return (item, slider)
    }

    private func rebuildOverlays() {
        overlays.forEach { $0.close() }
        overlays = NSScreen.screens.map { screen in
            OverlayScreenController(
                screen: screen,
                config: config,
                showInScreenshots: showInScreenshots,
                showOverFullScreen: showOverFullScreen
            )
        }
        applyPauseState()
    }

    private func registerLifecycleObservers() {
        let wsCenter = NSWorkspace.shared.notificationCenter
        wsCenter.addObserver(self, selector: #selector(onSystemSuspend), name: NSWorkspace.screensDidSleepNotification, object: nil)
        wsCenter.addObserver(self, selector: #selector(onSystemSuspend), name: NSWorkspace.sessionDidResignActiveNotification, object: nil)
        wsCenter.addObserver(self, selector: #selector(onSystemResume), name: NSWorkspace.screensDidWakeNotification, object: nil)
        wsCenter.addObserver(self, selector: #selector(onSystemResume), name: NSWorkspace.sessionDidBecomeActiveNotification, object: nil)

        NotificationCenter.default.addObserver(
            self,
            selector: #selector(onScreensChanged),
            name: NSApplication.didChangeScreenParametersNotification,
            object: nil
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(onPowerStateChanged),
            name: Notification.Name.NSProcessInfoPowerStateDidChange,
            object: nil
        )
    }

    private func propagateConfig() {
        overlays.forEach { $0.updateConfig(config) }
    }

    private func applyPauseState() {
        let shouldPause = userPaused || systemSuspended
        overlays.forEach { $0.setPaused(shouldPause) }
    }

    @objc private func selectSnowMode() {
        config.mode = FV_WEATHER_SNOW.rawValue
        snowModeItem?.state = .on
        rainModeItem?.state = .off
        clearItem?.title = "Clear Snow"
        refreshPresetTitles()
        updateStatusIcon()
        propagateConfig()
    }

    @objc private func selectRainMode() {
        config.mode = FV_WEATHER_RAIN.rawValue
        snowModeItem?.state = .off
        rainModeItem?.state = .on
        clearItem?.title = "Wipe Windows"
        refreshPresetTitles()
        updateStatusIcon()
        propagateConfig()
    }

    @objc private func selectIntensityPreset(_ sender: NSMenuItem) {
        activePreset = UInt32(sender.tag)
        config = fv_config_with_preset(config, activePreset)
        intensitySlider?.doubleValue = Double(config.intensity)
        windSlider?.doubleValue = Double(config.wind)
        refreshPresetTitles()
        refreshWindModeStates()
        propagateConfig()
    }

    @objc private func selectWindMode(_ sender: NSMenuItem) {
        config = fv_config_with_wind_mode(config, UInt32(sender.tag))
        windSlider?.doubleValue = Double(config.wind)
        refreshWindModeStates()
        propagateConfig()
    }

    @objc private func onIntensityChanged(_ sender: NSSlider) {
        config.intensity = Float(sender.doubleValue)
        config.storm_factor = max(0.0, (config.intensity - 0.35) / 0.65)
        propagateConfig()
    }

    @objc private func onWindChanged(_ sender: NSSlider) {
        config = fv_config_with_custom_wind(config, Float(sender.doubleValue))
        refreshWindModeStates()
        propagateConfig()
    }

    @objc private func onOpacityChanged(_ sender: NSSlider) {
        config.opacity = Float(sender.doubleValue)
        propagateConfig()
    }

    @objc private func toggleAccumulateWindows(_ sender: NSMenuItem) {
        config.accumulate_windows.toggle()
        sender.state = config.accumulate_windows ? .on : .off
        propagateConfig()
    }

    @objc private func toggleAccumulateDock(_ sender: NSMenuItem) {
        config.accumulate_dock.toggle()
        sender.state = config.accumulate_dock ? .on : .off
        propagateConfig()
    }

    @objc private func toggleAccumulateGround(_ sender: NSMenuItem) {
        config.accumulate_ground.toggle()
        sender.state = config.accumulate_ground ? .on : .off
        propagateConfig()
    }

    @objc private func toggleMeltSnow(_ sender: NSMenuItem) {
        config.melt_enabled.toggle()
        sender.state = config.melt_enabled ? .on : .off
        propagateConfig()
    }

    @objc private func toggleShowInScreenshots(_ sender: NSMenuItem) {
        showInScreenshots.toggle()
        sender.state = showInScreenshots ? .on : .off
        overlays.forEach { $0.setShowInScreenshots(showInScreenshots) }
    }

    @objc private func toggleShowOverFullScreen(_ sender: NSMenuItem) {
        showOverFullScreen.toggle()
        sender.state = showOverFullScreen ? .on : .off
        overlays.forEach { $0.setShowOverFullScreen(showOverFullScreen) }
    }

    @objc private func togglePause(_ sender: NSMenuItem) {
        userPaused.toggle()
        sender.state = userPaused ? .on : .off
        applyPauseState()
    }

    @objc private func onClearSnow() {
        overlays.forEach { $0.clearSnow() }
    }

    @objc private func onQuit() {
        NSApp.terminate(nil)
    }

    @objc private func onSystemSuspend() {
        systemSuspended = true
        applyPauseState()
    }

    @objc private func onSystemResume() {
        systemSuspended = false
        applyPauseState()
    }

    @objc private func onScreensChanged() {
        rebuildOverlays()
    }

    @objc private func onPowerStateChanged() {
        for (overlay, screen) in zip(overlays, NSScreen.screens) {
            overlay.refreshFrameRate(for: screen)
        }
    }
}
