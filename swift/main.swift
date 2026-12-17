// SpeakUp: hold a key (Right Option by default) to dictate. Local whisper.cpp transcribes, a local LLM cleans up,
// and the text is pasted into the focused app. Nothing leaves this Mac.
import AppKit
import AVFoundation
import ApplicationServices
import ServiceManagement

let home = FileManager.default.homeDirectoryForCurrentUser.path
let root = "\(home)/.speakup"
let whisperModel = "\(root)/models/ggml-large-v3-turbo-q5_0.bin"
let llmModel = "\(root)/models/qwen2.5-1.5b-instruct-q4_k_m.gguf"
let cleanupScript = "\(root)/cleanup.py"
let whisperPort = 8178, llmPort = 8179
/// The dictation shortcut: a lone modifier key (hold Right ⌥) or a key combo (⌃⌥D, F5).
struct Binding: Codable, Equatable {
    var modifierOnly: Bool
    var code: UInt16
    var mods: UInt64     // ⌘⌥⌃⇧ the combo needs (combos only)
    var name: String
    static let standard = Binding(modifierOnly: true, code: 61, mods: 0, name: "Right ⌥ Option")
}

let comboMods: CGEventFlags = [.maskCommand, .maskAlternate, .maskControl, .maskShift]

/// The flag a modifier key sets, and its name, by key code.
let modifierKeys: [UInt16: (CGEventFlags, String)] = [
    54: (.maskCommand, "Right ⌘ Command"), 55: (.maskCommand, "Left ⌘ Command"),
    56: (.maskShift, "Left ⇧ Shift"), 60: (.maskShift, "Right ⇧ Shift"),
    58: (.maskAlternate, "Left ⌥ Option"), 61: (.maskAlternate, "Right ⌥ Option"),
    59: (.maskControl, "Left ⌃ Control"), 62: (.maskControl, "Right ⌃ Control"),
    63: (.maskSecondaryFn, "fn"),
]

let keyNames: [UInt16: String] = [
    49: "Space", 36: "↩", 48: "⇥", 51: "⌫", 117: "⌦", 123: "←", 124: "→", 125: "↓", 126: "↑",
    115: "Home", 119: "End", 116: "Page Up", 121: "Page Down",
    122: "F1", 120: "F2", 99: "F3", 118: "F4", 96: "F5", 97: "F6", 98: "F7", 100: "F8", 101: "F9",
    109: "F10", 103: "F11", 111: "F12", 105: "F13", 107: "F14", 113: "F15", 106: "F16", 64: "F17", 79: "F18", 80: "F19",
]
let functionKeyCodes: Set<UInt16> = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80]

func modsName(_ f: CGEventFlags) -> String {
    (f.contains(.maskControl) ? "⌃" : "") + (f.contains(.maskAlternate) ? "⌥" : "") +
    (f.contains(.maskShift) ? "⇧" : "") + (f.contains(.maskCommand) ? "⌘" : "")
}

func keyName(_ code: UInt16, _ e: CGEvent) -> String {
    if let n = keyNames[code] { return n }
    var len = 0; var chars = [UniChar](repeating: 0, count: 4)
    e.keyboardGetUnicodeString(maxStringLength: 4, actualStringLength: &len, unicodeString: &chars)
    let s = String(utf16CodeUnits: chars, count: len).uppercased()
    return s.isEmpty || s.unicodeScalars.allSatisfy({ $0.value < 32 }) ? "Key \(code)" : s
}

enum Mode: String { case hold, toggle }

extension NSFont {
    func bold() -> NSFont { NSFontManager.shared.convert(self, toHaveTrait: .boldFontMask) }
}

func log(_ s: String) {
    let line = "\(ISO8601DateFormatter().string(from: Date())) \(s)\n"
    let url = URL(fileURLWithPath: "\(root)/app.log")
    if let h = try? FileHandle(forWritingTo: url) { h.seekToEndOfFile(); h.write(line.data(using: .utf8)!); h.closeFile() }
    else { try? line.write(to: url, atomically: true, encoding: .utf8) }
}

@discardableResult
func run(_ path: String, _ args: [String], stdin: String? = nil) -> String {
    let p = Process(); p.executableURL = URL(fileURLWithPath: path); p.arguments = args
    let out = Pipe(); p.standardOutput = out; p.standardError = FileHandle.nullDevice
    let inp = Pipe(); if stdin != nil { p.standardInput = inp }
    do { try p.run() } catch { return "" }
    if let s = stdin { inp.fileHandleForWriting.write(s.data(using: .utf8)!); inp.fileHandleForWriting.closeFile() }
    let data = out.fileHandleForReading.readDataToEndOfFile(); p.waitUntilExit()
    return String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
}

func portOpen(_ port: Int) -> Bool {
    var req = URLRequest(url: URL(string: "http://127.0.0.1:\(port)/")!); req.timeoutInterval = 0.5
    let sem = DispatchSemaphore(value: 0); var ok = false
    URLSession.shared.dataTask(with: req) { _, r, _ in ok = r != nil; sem.signal() }.resume()
    sem.wait(); return ok
}

enum Phase { case starting, ready, recording, processing, failed(String) }

struct Entry: Codable { let text: String; let date: Date }

final class App: NSObject, NSApplicationDelegate, NSMenuDelegate {
    var item: NSStatusItem!
    var servers: [Process] = []
    var recorder: AVAudioRecorder?
    var recording = false, busy = false
    var useLLM = UserDefaults.standard.object(forKey: "useLLM") as? Bool ?? true
    var recent: [Entry] = (try? JSONDecoder().decode([Entry].self, from: UserDefaults.standard.data(forKey: "recent") ?? Data())) ?? []
    var lastText: String { recent.first?.text ?? "" }
    let wav = URL(fileURLWithPath: "\(root)/last.wav")
    var phase = Phase.starting { didSet { DispatchQueue.main.async { self.refreshStatusRow() } } }
    var statusRow: NSMenuItem?
    var binding: Binding = (try? JSONDecoder().decode(Binding.self, from: UserDefaults.standard.data(forKey: "binding") ?? Data())) ?? .standard
    var tap: CFMachPort?
    var capturing = false, capMod: UInt16? = nil, capOther = false
    var capPanel: NSPanel?, capLabel: NSTextField?, capHint: NSTextField?
    var mode = Mode(rawValue: UserDefaults.standard.string(forKey: "mode") ?? "") ?? .hold
    var keyIsDown = false, comboUsed = false, pressedAt = Date()

    func applicationDidFinishLaunching(_ n: Notification) {
        item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        setIcon("mic")
        let menu = NSMenu(); menu.delegate = self; menu.autoenablesItems = false
        item.menu = menu

        AVCaptureDevice.requestAccess(for: .audio) { ok in if !ok { log("microphone denied") } }
        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        if !AXIsProcessTrustedWithOptions(opts) { log("accessibility not yet granted") }

        installTap()

        DispatchQueue.global().async { self.startServers() }
    }

    // MARK: menu

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()

        // Status
        let row = NSMenuItem(title: "", action: nil, keyEquivalent: ""); row.isEnabled = false
        statusRow = row; refreshStatusRow(); menu.addItem(row)

        // Problems that stop it from working, only when they apply
        if AVCaptureDevice.authorizationStatus(for: .audio) != .authorized {
            menu.addItem(action("Allow Microphone Access…", "exclamationmark.triangle.fill", #selector(openMicSettings),
                                subtitle: "SpeakUp can't hear you yet", tint: .systemOrange))
        }
        if !AXIsProcessTrusted() {
            menu.addItem(action("Allow Accessibility…", "exclamationmark.triangle.fill", #selector(requestAX),
                                subtitle: "Needed to paste text for you", tint: .systemOrange))
        }

        // Recent dictations
        menu.addItem(.separator())
        menu.addItem(.sectionHeader(title: "Recent"))
        if recent.isEmpty {
            let empty = NSMenuItem(title: "Nothing yet", action: nil, keyEquivalent: ""); empty.isEnabled = false
            menu.addItem(empty)
        }
        for (i, e) in recent.prefix(5).enumerated() {
            let it = action(truncate(e.text, 42), nil, #selector(copyRecent(_:)), subtitle: ago(e.date) + " · click to copy")
            it.tag = i; it.toolTip = e.text
            if i == 0 { it.keyEquivalent = "c"; it.keyEquivalentModifierMask = [.command, .shift] }
            menu.addItem(it)
        }
        if !recent.isEmpty { menu.addItem(action("Show All History", "clock.arrow.circlepath", #selector(openHistory))) }

        // Settings
        menu.addItem(.separator())
        menu.addItem(.sectionHeader(title: "Settings"))
        let sc = action("Shortcut: \(binding.name)", "keyboard", #selector(startCapture),
                        subtitle: tap == nil ? "Not active yet: click to finish setup" : "Click to set a new shortcut")
        menu.addItem(sc)
        let hf = action("Hands-free", "hand.raised", #selector(toggleMode),
                        subtitle: mode == .toggle ? "Press once to start, again to stop" : "Off: hold the shortcut while you talk")
        hf.state = mode == .toggle ? .on : .off; menu.addItem(hf)
        let ai = action("AI Cleanup", "wand.and.stars", #selector(toggleLLM),
                        subtitle: useLLM ? "Fixes punctuation and grammar" : "Off: only removes um/uh and repeats")
        ai.state = useLLM ? .on : .off; menu.addItem(ai)
        let login = action("Open at Login", "power", #selector(toggleLogin))
        login.state = SMAppService.mainApp.status == .enabled ? .on : .off; menu.addItem(login)
        let mic = NSMenuItem(title: "Microphone", action: nil, keyEquivalent: "")
        mic.image = NSImage(systemSymbolName: "mic", accessibilityDescription: nil)
        mic.subtitle = AVCaptureDevice.default(for: .audio)?.localizedName ?? "None found"
        mic.isEnabled = false; menu.addItem(mic)

        menu.addItem(.separator())
        menu.addItem(action("Quit SpeakUp", nil, #selector(quit), key: "q"))
    }

    func action(_ title: String, _ symbol: String?, _ sel: Selector, subtitle: String? = nil, key: String = "", tint: NSColor? = nil) -> NSMenuItem {
        let it = NSMenuItem(title: title, action: sel, keyEquivalent: key); it.target = self
        if let symbol { it.image = symbolImage(symbol, tint) }
        it.subtitle = subtitle
        return it
    }

    func symbolImage(_ name: String, _ tint: NSColor? = nil) -> NSImage? {
        let img = NSImage(systemSymbolName: name, accessibilityDescription: nil)
        guard let tint else { return img }
        return img?.withSymbolConfiguration(.init(paletteColors: [tint]))
    }

    func refreshStatusRow() {
        guard let row = statusRow else { return }
        let (title, color, sub): (String, NSColor, String) = {
            switch phase {
            case .starting: return ("Starting…", .systemYellow, "Loading the speech models")
            case .ready: return ("Ready", .systemGreen, mode == .hold ? "Hold \(binding.name) and speak" : "Press \(binding.name) to start")
            case .recording: return ("Listening…", .systemRed, (mode == .hold ? "Let go of \(binding.name) to finish" : "Press \(binding.name) to finish") + " · esc cancels")
            case .processing: return ("Transcribing…", .systemBlue, useLLM ? "Writing it down and tidying it up" : "Writing it down")
            case .failed(let m): return ("Not working", .systemRed, m)
            }
        }()
        row.attributedTitle = NSAttributedString(string: title, attributes: [.font: NSFont.menuFont(ofSize: 0).bold(), .foregroundColor: NSColor.labelColor])
        row.image = symbolImage("circle.fill", color)?.withSymbolConfiguration(.init(pointSize: 8, weight: .regular))
        row.subtitle = sub + (wordsToday > 0 ? " · \(wordsToday) words today" : "")
    }

    var wordsToday: Int {
        recent.filter { Calendar.current.isDateInToday($0.date) }.reduce(0) { $0 + $1.text.split(separator: " ").count }
    }

    func truncate(_ s: String, _ n: Int) -> String { s.count > n ? String(s.prefix(n)).trimmingCharacters(in: .whitespaces) + "…" : s }

    func ago(_ d: Date) -> String {
        let f = RelativeDateTimeFormatter(); f.unitsStyle = .short
        return Date().timeIntervalSince(d) < 60 ? "just now" : f.localizedString(for: d, relativeTo: Date())
    }

    func remember(_ text: String) {
        recent.insert(Entry(text: text, date: Date()), at: 0)
        recent = Array(recent.prefix(50))
        UserDefaults.standard.set(try? JSONEncoder().encode(recent), forKey: "recent")
    }

    func setIcon(_ name: String) {
        let symbols = ["mic": "mic", "rec": "mic.fill", "busy": "ellipsis.circle", "err": "mic.slash"]
        DispatchQueue.main.async {
            let img = NSImage(systemSymbolName: symbols[name] ?? "mic", accessibilityDescription: "SpeakUp")
            img?.isTemplate = name != "rec"
            self.item.button?.image = name == "rec" ? img?.withSymbolConfiguration(.init(paletteColors: [.systemRed])) : img
        }
    }

    func startServers() {
        func spawn(_ bin: String, _ args: [String], _ port: Int) {
            if portOpen(port) { return }  // already running (e.g. from a previous launch)
            let p = Process(); p.executableURL = URL(fileURLWithPath: bin); p.arguments = args
            p.standardOutput = FileHandle.nullDevice; p.standardError = FileHandle.nullDevice
            do { try p.run(); servers.append(p) } catch { log("failed to start \(bin): \(error)") }
        }
        spawn("/opt/homebrew/bin/whisper-server", ["-m", whisperModel, "--host", "127.0.0.1", "--port", "\(whisperPort)", "-nt"], whisperPort)
        spawn("/opt/homebrew/bin/llama-server", ["-m", llmModel, "--host", "127.0.0.1", "--port", "\(llmPort)", "-c", "4096", "-ngl", "99"], llmPort)
        for _ in 0..<120 { if portOpen(whisperPort) && portOpen(llmPort) { break }; Thread.sleep(forTimeInterval: 0.5) }
        phase = portOpen(whisperPort) ? .ready : .failed("Speech model didn't start. See ~/.speakup/app.log")
    }

    // MARK: keyboard

    /// A keyboard event tap: sees every key first, so a combo shortcut can be kept from reaching the app
    /// underneath. Needs Accessibility; until that is granted, retries every 2 seconds.
    func installTap() {
        let mask = (1 << CGEventType.keyDown.rawValue) | (1 << CGEventType.keyUp.rawValue) | (1 << CGEventType.flagsChanged.rawValue)
        let cb: CGEventTapCallBack = { _, type, event, info in
            let me = Unmanaged<App>.fromOpaque(info!).takeUnretainedValue()
            if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
                if let t = me.tap { CGEvent.tapEnable(tap: t, enable: true) }
                return Unmanaged.passUnretained(event)
            }
            return me.handle(type, event) ? nil : Unmanaged.passUnretained(event)
        }
        guard let t = CGEvent.tapCreate(tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap,
                                        eventsOfInterest: CGEventMask(mask), callback: cb,
                                        userInfo: Unmanaged.passUnretained(self).toOpaque()) else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 2) { self.installTap() }
            return
        }
        tap = t
        CFRunLoopAddSource(CFRunLoopGetMain(), CFMachPortCreateRunLoopSource(nil, t, 0), .commonModes)
        CGEvent.tapEnable(tap: t, enable: true)
        log("keyboard tap ready")
    }

    /// Returns true to swallow the event.
    func handle(_ type: CGEventType, _ e: CGEvent) -> Bool {
        let code = UInt16(e.getIntegerValueField(.keyboardEventKeycode))
        let repeatKey = e.getIntegerValueField(.keyboardEventAutorepeat) != 0
        if capturing { return false }  // the shortcut window reads keys itself

        if type == .keyDown && code == 53 && recording { cancelRecording(); return true }  // esc

        if binding.modifierOnly {
            if type == .flagsChanged, code == binding.code, let (flag, _) = modifierKeys[code] {
                pressed(e.flags.contains(flag))
            } else if keyIsDown && (type == .keyDown || type == .flagsChanged) {
                comboUsed = true  // the key is part of some other shortcut, like ⌥⌘ or ⌥←
                if mode == .hold && recording { cancelRecording() }
            }
            return false
        }

        // A key combo
        guard code == binding.code else { return false }
        if type == .keyDown && e.flags.intersection(comboMods).rawValue == binding.mods {
            if !repeatKey { comboUsed = false; pressed(true) }
            return true
        }
        if type == .keyUp && keyIsDown { pressed(false); return true }
        return false
    }

    func pressed(_ down: Bool) {
        if down == keyIsDown { return }
        keyIsDown = down
        switch mode {
        case .hold:
            if down { comboUsed = false; if !recording && !busy { startRecording() } }
            else if recording { stopRecording() }
        case .toggle:
            if down { comboUsed = false; pressedAt = Date(); return }
            // a lone modifier only toggles on a clean, short tap, so using it in shortcuts does nothing
            if binding.modifierOnly && (comboUsed || Date().timeIntervalSince(pressedAt) > 0.6) { return }
            if recording { stopRecording() } else if !busy { startRecording() }
        }
    }

    // MARK: setting a shortcut

    @objc func startCapture() {
        if recording { cancelRecording() }
        capturing = true; capMod = nil; capOther = false; keyIsDown = false
        showCapturePanel()
    }

    func capture(_ type: CGEventType, _ code: UInt16, _ e: CGEvent) -> Bool {
        switch type {
        case .flagsChanged:
            guard let (flag, name) = modifierKeys[code] else { return false }
            let down = e.flags.contains(flag)
            if down {
                if capMod == nil { capMod = code; capOther = false } else { capOther = true }
                capLabel?.stringValue = modsName(e.flags.intersection(comboMods)) + (code == 63 ? "fn" : "") + " …"
            } else if code == capMod {
                if !capOther { finishCapture(Binding(modifierOnly: true, code: code, mods: 0, name: name)) }
                capMod = nil
            }
            return false
        case .keyDown:
            capOther = true
            let mods = e.flags.intersection(comboMods)
            if code == 53 && mods.isEmpty { finishCapture(nil); return true }  // esc
            if mods.isEmpty && !functionKeyCodes.contains(code) {
                capHint?.stringValue = "Add ⌃, ⌥, ⌘ or ⇧ to that key, so normal typing still works."
                return true
            }
            finishCapture(Binding(modifierOnly: false, code: code, mods: mods.rawValue, name: modsName(mods) + keyName(code, e)))
            return true
        default:
            return true
        }
    }

    func finishCapture(_ b: Binding?) {
        capturing = false
        if let b {
            binding = b
            UserDefaults.standard.set(try? JSONEncoder().encode(b), forKey: "binding")
            capLabel?.stringValue = b.name
            capHint?.stringValue = "Saved."
            refreshStatusRow()
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + (b == nil ? 0 : 0.7)) { self.endCaptureUI(); self.capPanel?.orderOut(nil) }
    }

    var keyMonitor: Any?, permTimer: Timer?
    var permRow: NSStackView?, permText: NSTextField?

    func showCapturePanel() {
        if capPanel == nil {
            let p = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 420, height: 230),
                            styleMask: [.titled, .closable], backing: .buffered, defer: false)
            p.title = "SpeakUp Shortcut"; p.level = .floating; p.isReleasedWhenClosed = false; p.becomesKeyOnlyIfNeeded = false
            let title = NSTextField(labelWithString: "Press the shortcut you want")
            title.font = .systemFont(ofSize: 13, weight: .medium); title.alignment = .center
            let label = NSTextField(labelWithString: "")
            label.font = .systemFont(ofSize: 28, weight: .semibold); label.alignment = .center
            let hint = NSTextField(wrappingLabelWithString: "")
            hint.font = .systemFont(ofSize: 11); hint.textColor = .secondaryLabelColor; hint.alignment = .center
            hint.preferredMaxLayoutWidth = 370

            let warn = NSImageView(image: NSImage(systemSymbolName: "exclamationmark.triangle.fill", accessibilityDescription: nil)!)
            warn.contentTintColor = .systemOrange
            let ptext = NSTextField(wrappingLabelWithString: "")
            ptext.font = .systemFont(ofSize: 11); ptext.preferredMaxLayoutWidth = 250
            let btn = NSButton(title: "Allow…", target: self, action: #selector(requestAX))
            btn.bezelStyle = .rounded
            let row = NSStackView(views: [warn, ptext, btn]); row.orientation = .horizontal; row.spacing = 8; row.alignment = .centerY

            let stack = NSStackView(views: [title, label, hint, row]); stack.orientation = .vertical; stack.spacing = 10
            stack.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 18, right: 20)
            p.contentView = stack
            capPanel = p; capLabel = label; capHint = hint; permRow = row; permText = ptext
            NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: p, queue: .main) { [weak self] _ in
                self?.endCaptureUI()
            }
        }
        capLabel?.stringValue = binding.name
        capHint?.stringValue = "One key such as Right ⌥ or fn, or a combo such as ⌃⌥Space or F5. Esc cancels."
        updatePermRow()
        permTimer?.invalidate()
        permTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in self?.updatePermRow() }

        // The window reads keys itself, so setting a shortcut needs no permission.
        if keyMonitor == nil {
            keyMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .flagsChanged]) { [weak self] ev in
                guard let self, self.capturing, let cg = ev.cgEvent else { return ev }
                let type: CGEventType = ev.type == .keyDown ? .keyDown : .flagsChanged
                return self.capture(type, ev.keyCode, cg) ? nil : ev
            }
        }
        NSApp.activate(ignoringOtherApps: true)
        capPanel?.center(); capPanel?.makeKeyAndOrderFront(nil)
    }

    func updatePermRow() {
        let ok = AXIsProcessTrusted() && tap != nil
        permRow?.isHidden = ok
        permText?.stringValue = AXIsProcessTrusted()
            ? "Permission granted. Turning the shortcut on…"
            : "The shortcut can't work in other apps until SpeakUp is allowed in Accessibility."
    }

    func endCaptureUI() {
        capturing = false
        permTimer?.invalidate(); permTimer = nil
        if let m = keyMonitor { NSEvent.removeMonitor(m); keyMonitor = nil }
    }

    /// Asking with the prompt option is what adds SpeakUp to the Accessibility list, so there is a switch to turn on.
    @objc func requestAX() {
        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
        openAXSettings()
    }

    func cancelRecording() {
        recorder?.stop(); recording = false
        setIcon("mic"); phase = .ready
    }

    func startRecording() {
        let settings: [String: Any] = [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16000, AVNumberOfChannelsKey: 1,
                                       AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false]
        do {
            recorder = try AVAudioRecorder(url: wav, settings: settings)
            guard recorder?.record() == true else { setIcon("err"); return }
            recording = true; setIcon("rec"); phase = .recording
        } catch { log("record error: \(error)"); setIcon("err") }
    }

    func stopRecording() {
        let dur = recorder?.currentTime ?? 0
        recorder?.stop(); recording = false
        if dur < 0.3 { setIcon("mic"); phase = .ready; return }  // a tap, not dictation
        busy = true; setIcon("busy"); phase = .processing
        DispatchQueue.global().async {
            let text = self.process()
            DispatchQueue.main.async {
                self.busy = false; self.setIcon("mic"); self.phase = .ready
                if !text.isEmpty { self.remember(text); self.paste(text) }
            }
        }
    }

    func process() -> String {
        let t0 = Date()
        let json = run("/usr/bin/curl", ["-s", "--max-time", "60", "http://127.0.0.1:\(whisperPort)/inference",
                                         "-F", "file=@\(wav.path)", "-F", "response_format=json", "-F", "temperature=0"])
        guard let d = json.data(using: .utf8), let obj = try? JSONSerialization.jsonObject(with: d) as? [String: Any],
              var raw = obj["text"] as? String else { log("whisper failed: \(json.prefix(200))"); return "" }
        raw = raw.replacingOccurrences(of: #"\[[^\]]{1,40}\]|\([^)0-9.,!?]{1,40}\)"#, with: "", options: .regularExpression)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        if raw.isEmpty { return "" }
        let t1 = Date()
        let args = useLLM ? [cleanupScript] : [cleanupScript, "--rules-only"]
        var clean = run("/opt/homebrew/bin/python3", args, stdin: raw)
        if clean.isEmpty { clean = raw }
        let line = String(format: "[stt %.2fs, cleanup %.2fs]\nRAW:   %@\nCLEAN: %@\n\n", t1.timeIntervalSince(t0), Date().timeIntervalSince(t1), raw, clean)
        if let h = FileHandle(forWritingAtPath: "\(root)/history.txt") { h.seekToEndOfFile(); h.write(line.data(using: .utf8)!); h.closeFile() }
        else { try? line.write(toFile: "\(root)/history.txt", atomically: true, encoding: .utf8) }
        return clean
    }

    func paste(_ text: String) {
        let pb = NSPasteboard.general
        let saved = pb.string(forType: .string)
        pb.clearContents(); pb.setString(text, forType: .string)
        guard AXIsProcessTrusted() else { return }  // left on the clipboard; the menu shows how to fix it
        let src = CGEventSource(stateID: .combinedSessionState)
        let v: CGKeyCode = 9
        let down = CGEvent(keyboardEventSource: src, virtualKey: v, keyDown: true); down?.flags = .maskCommand
        let up = CGEvent(keyboardEventSource: src, virtualKey: v, keyDown: false); up?.flags = .maskCommand
        down?.post(tap: .cghidEventTap); up?.post(tap: .cghidEventTap)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) {
            if let s = saved { pb.clearContents(); pb.setString(s, forType: .string) }
        }
    }

    @objc func toggleMode() {
        if recording { cancelRecording() }
        mode = mode == .hold ? .toggle : .hold
        UserDefaults.standard.set(mode.rawValue, forKey: "mode"); refreshStatusRow()
    }
    @objc func toggleLLM() { useLLM.toggle(); UserDefaults.standard.set(useLLM, forKey: "useLLM") }
    @objc func copyRecent(_ sender: NSMenuItem) {
        guard recent.indices.contains(sender.tag) else { return }
        NSPasteboard.general.clearContents(); NSPasteboard.general.setString(recent[sender.tag].text, forType: .string)
    }
    @objc func openHistory() { NSWorkspace.shared.open(URL(fileURLWithPath: "\(root)/history.txt")) }
    @objc func openMicSettings() { NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")!) }
    @objc func openAXSettings() { NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")!) }
    @objc func toggleLogin() {
        do {
            if SMAppService.mainApp.status == .enabled { try SMAppService.mainApp.unregister() } else { try SMAppService.mainApp.register() }
        } catch { log("login item: \(error)") }
    }
    @objc func quit() { servers.forEach { $0.terminate() }; NSApp.terminate(nil) }
    func applicationWillTerminate(_ n: Notification) { servers.forEach { $0.terminate() } }
}

let app = NSApplication.shared
let delegate = App()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
