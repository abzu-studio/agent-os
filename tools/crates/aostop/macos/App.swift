// aostop for macOS: the task manager with AI agents' share of the machine,
// in Liquid Glass. The numbers come from `aostop --feed` (the same Rust code
// and JSON as the companion app's task tab), run only while the window shows.

import SwiftUI

struct Proc: Identifiable {
    let id: Int32
    let name: String
    let cpu: Double
    let mem: Double
    let agent: Bool
}

enum Sort: String, CaseIterable { case cpu = "CPU", mem = "Memory" }

@MainActor @Observable final class Top {
    var cpu = 0.0
    var load = 0.0
    var agentCpu = 0.0
    var agentMem = 0.0
    var mem = (used: 0.0, total: 1.0)
    var swap = (used: 0.0, total: 0.0)
    var cores: [Double] = []
    var procs: [Proc] = []
    var cpuH = Hist()
    var agentCpuH = Hist()
    var memH = Hist()
    var agentMemH = Hist()
    let engine = Engine("aostop", ["--feed"])

    init() { engine.onLine = { [weak self] in self?.take($0) } }

    private func take(_ j: [String: Any]) {
        let num = { (k: String) in (j[k] as? NSNumber)?.doubleValue ?? 0 }
        let pair = { (k: String) -> (Double, Double) in
            let a = (j[k] as? [NSNumber] ?? []).map(\.doubleValue)
            return (a.first ?? 0, a.count > 1 ? a[1] : 0)
        }
        (cpu, load) = (num("cpu"), num("load"))
        (agentCpu, agentMem) = pair("agent")
        let m = pair("mem"), s = pair("swap")
        (mem, swap) = ((m.0, max(m.1, 1)), s)
        cores = (j["cores"] as? [NSNumber] ?? []).map(\.doubleValue)
        procs = (j["p"] as? [[Any]] ?? []).compactMap { r in
            guard r.count >= 6, let pid = (r[0] as? NSNumber)?.int32Value, let name = r[1] as? String
            else { return nil }
            let n = { (i: Int) in (r[i] as? NSNumber)?.doubleValue ?? 0 }
            return Proc(id: pid, name: name, cpu: n(2), mem: n(3), agent: n(5) != 0)
        }
        cpuH.push(cpu)
        agentCpuH.push(agentCpu)
        memH.push(mem.used / mem.total)
        agentMemH.push(agentMem / mem.total)
    }
}

@main struct AostopApp: App {
    @NSApplicationDelegateAdaptor(OneWindow.self) var delegate
    @State private var top = Top()
    var body: some Scene {
        Window("aostop", id: "main") {
            Root(top: top)
                .frame(minWidth: 760, minHeight: 520)
                .seeThrough()
                .onAppear { top.engine.follow() }
        }
        .windowStyle(.hiddenTitleBar)
        .windowBackgroundDragBehavior(.enabled)
        .defaultSize(width: 1080, height: 720)
    }
}

struct Root: View {
    let top: Top
    @State private var sort = Sort.cpu
    @State private var agentsOnly = false
    @State private var sel: Int32?
    @State private var ending: Int32?

    var body: some View {
        GlassEffectContainer(spacing: 12) {
            HStack(spacing: 12) {
                VStack(spacing: 12) {
                    cpuPane
                    memPane
                }
                VStack(spacing: 12) {
                    agentPane
                    procPane
                }
                .frame(maxWidth: 420)
            }
        }
        .padding(12)
        .padding(.top, 16)
    }

    private var cpuPane: some View {
        Tile(label: "CPU", big: Big(value: pct(top.cpu), unit: "%"),
             sub: "\(top.cores.count) threads · load \(String(format: "%.2f", top.load))",
             agent: "agents \(pct(top.agentCpu))%") {
            ZStack {
                Trace(hist: top.cpuH, color: .accent)
                Trace(hist: top.agentCpuH, color: .signal)
            }
        }
    }

    private var memPane: some View {
        Tile(label: "Memory",
             big: Big(value: String(format: "%.1f", top.mem.used / Double(1 << 30)),
                      unit: String(format: "/ %.0f GB", top.mem.total / Double(1 << 30))),
             sub: "swap \(bytes(top.swap.used))",
             agent: "agents \(bytes(top.agentMem))") {
            ZStack {
                Trace(hist: top.memH, color: .accent)
                Trace(hist: top.agentMemH, color: .signal)
            }
        }
    }

    private var agentPane: some View {
        let agents = top.procs.filter(\.agent)
        return VStack(alignment: .leading, spacing: 10) {
            Caps("Agents", .signal)
            Big(value: "\(agents.count)", unit: agents.count == 1 ? "process" : "processes")
            Text("\(pct(top.agentCpu))% CPU · \(bytes(top.agentMem))")
                .font(.callout).foregroundStyle(.secondary)
            Meter(value: top.agentCpu, color: .signal)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(22)
        .pane(agents.isEmpty ? nil : .signal)
    }

    private var procPane: some View {
        let rows = top.procs
            .filter { !agentsOnly || $0.agent }
            .sorted { sort == .cpu ? $0.cpu > $1.cpu : $0.mem > $1.mem }
            .prefix(40)
        return VStack(spacing: 0) {
            HStack(spacing: 6) {
                ForEach(Sort.allCases, id: \.self) { s in
                    Button(s.rawValue) { sort = s }
                        .buttonStyle(.glass)
                        .tint(sort == s ? .accent : nil)
                }
                Spacer()
                Toggle("Agents", isOn: $agentsOnly).toggleStyle(.button).buttonStyle(.glass)
                    .tint(agentsOnly ? .signal : nil)
            }
            .padding(12)
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(rows) { p in row(p) }
                }
            }
            if let pid = sel, let p = top.procs.first(where: { $0.id == pid }) {
                HStack {
                    Text(p.name).lineLimit(1)
                    Spacer()
                    Button(ending == pid ? "Force quit" : "End") { end(pid) }
                        .buttonStyle(.glassProminent)
                        .tint(ending == pid ? .red : .accent)
                }
                .padding(12)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .frame(maxHeight: .infinity)
        .pane()
        .animation(.smooth, value: sel)
    }

    private func row(_ p: Proc) -> some View {
        HStack(spacing: 10) {
            Rectangle().fill(sel == p.id ? Color.accent : .clear).frame(width: 2)
            Text(p.name)
                .foregroundStyle(p.agent ? Color.signal : .primary)
                .lineLimit(1)
            Spacer()
            Text(sort == .cpu ? String(format: "%.1f%%", p.cpu * 100) : bytes(p.mem))
                .font(.system(.callout, design: .monospaced))
                .foregroundStyle(.secondary)
        }
        .frame(height: 28)
        .padding(.trailing, 14)
        .background(sel == p.id ? Color.accent.opacity(0.14) : .clear)
        .contentShape(Rectangle())
        .onTapGesture { sel = sel == p.id ? nil : p.id }
    }

    /// SIGTERM, and SIGKILL for a process that ignored it.
    private func end(_ pid: Int32) {
        if ending == pid {
            kill(pid, SIGKILL)
            (sel, ending) = (nil, nil)
        } else {
            kill(pid, SIGTERM)
            ending = pid
        }
    }

    private func pct(_ x: Double) -> String { String(format: "%.0f", x * 100) }
}

/// A resource: label, big number, detail, the agents' part, and its graph.
struct Tile<G: View>: View {
    let label: String
    let big: Big
    let sub: String
    let agent: String
    @ViewBuilder let graph: () -> G

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Caps(label)
            big
            HStack(spacing: 14) {
                Text(sub).foregroundStyle(.secondary)
                Text(agent).foregroundStyle(Color.signal)
            }
            .font(.callout)
            graph().padding(.top, 8)
        }
        .padding(22)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .pane()
    }
}
