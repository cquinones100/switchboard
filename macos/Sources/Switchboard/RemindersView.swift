import SwiftUI
import SwitchboardKit

/// What mission control's Reminders is drawn with (board 261): its rows, as
/// the Mac's Reminders lists them, and beside them the month and the chosen
/// one's tab. What they say is `MissionControl`'s.
struct RemindersTitle: View {
    let count: Int

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text("Reminders")
            Spacer(minLength: 8)
            Text("\(count)")
        }
        .font(.system(size: 22, weight: .bold)).foregroundStyle(Core.ItemState.needsYou.color)
        .padding(.horizontal, 12).padding(.top, 4)
    }
}

struct ReminderRow: View {
    let row: MissionControl.Row
    let isChosen: Bool
    let hasKeys: Bool

    var body: some View {
        let isOverdue = row.state == .failed
        let red = Core.ItemState.failed.color
        HStack(alignment: .top, spacing: 10) {
            Circle().strokeBorder(isOverdue ? AnyShapeStyle(red) : AnyShapeStyle(.tertiary), lineWidth: 1.5)
                .frame(width: 18, height: 18).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(row.title).fontWeight(.medium)
                HStack(spacing: 0) {
                    Text(row.under[0]).foregroundStyle(isOverdue ? AnyShapeStyle(red) : AnyShapeStyle(.secondary))
                        .layoutPriority(1)
                    if row.under.count > 1 { Text(" · \(row.under[1])").foregroundStyle(.secondary) }
                }
                .font(.system(size: 11))
            }
            .lineLimit(1)
            Spacer(minLength: 8)
            if let number = row.number {
                Text(number < 10 ? "M-\(number)".withMacKeys : "\(number)")
                    .font(.system(size: 11, weight: .medium)).foregroundStyle(.tertiary)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 9)
        .background(
            isChosen ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: RoundedRectangle(cornerRadius: 8))
        .modifier(Ring(isOn: isChosen && hasKeys, radius: 8))
        .overlay(alignment: .bottom) { if !isChosen { Divider() } }
    }
}

struct RemindersBeside: View {
    @Environment(\.look) private var look
    @Environment(\.openURL) private var openURL
    let control: MissionControl
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        // How late it is goes on by itself, with nothing else here changed.
        TimelineView(.everyMinute) { _ in facts }
    }

    private var facts: some View {
        let scroll = control.beside
        return GeometryReader { room in
            ScrolledText(
                top: scroll.top, last: scroll.last, moved: { act(.scroll($0)) },
                fits: { act(.fits(last: $0, rows: $1)) }
            ) {
                VStack(alignment: .leading, spacing: 0) {
                    MonthGrid(month: control.month, act: act)
                    Divider().padding(.top, 14).padding(.bottom, 16)
                    if let tab = control.remindedTab {
                        RemindedTabFacts(tab: tab, act: act)
                    } else {
                        DayWithout(day: control.chosenDayWords, act: act)
                    }
                }
                .padding(.horizontal, 24).padding(.vertical, 20)
                .frame(width: room.size.width, alignment: .topLeading)
                // What scrolls takes its own clicks; what is under it, the pane's.
                .contentShape(Rectangle()).onTapGesture { act(.read) }.onRightClick(menu)
                // A hosting view of its own, which takes none of these.
                .font(.system(size: 13)).environment(\.look, look).environment(\.openURL, openURL)
            }
        }
        // Another reminder is measured afresh, its scrolling having started over.
        .id(control.chosen(in: MissionControl.reminders)?.id)
        .modifier(Ring(isOn: control.focus == .beside, radius: 0))
        .contentShape(Rectangle()).onTapGesture { act(.read) }.onRightClick(menu)
    }

    private func menu() { act(.viewMenu(MissionControl.reminders)) }
}

private struct MonthGrid: View {
    let month: MissionControl.Month
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Text(month.title).font(.system(size: 15, weight: .bold))
                Spacer(minLength: 8)
                turn("‹ ⇧H", by: -1, "The month before")
                turn("⇧L ›", by: 1, "The month after")
            }
            Grid(horizontalSpacing: 0, verticalSpacing: 3) {
                GridRow {
                    ForEach(Array(month.weekdays.enumerated()), id: \.offset) { _, name in
                        Text(name).font(.system(size: 11)).foregroundStyle(.secondary).frame(maxWidth: .infinity)
                    }
                }
                .padding(.bottom, 4)
                ForEach(month.weeks, id: \.first?.id) { week in
                    GridRow { ForEach(week) { day in cell(day) } }
                }
            }
            .padding(.top, 10)
        }
    }

    private func turn(_ words: String, by: Int, _ says: String) -> some View {
        Button { act(.month(by)) } label: {
            Text(words).font(.system(size: 11, weight: .medium)).foregroundStyle(.secondary).padding(4)
        }
        .buttonStyle(Bare()).focusable(false).lit().accessibilityLabel(says)
    }

    private func cell(_ day: MissionControl.Month.Day) -> some View {
        let number: AnyShapeStyle =
            day.isToday ? AnyShapeStyle(.white) : day.isInMonth ? AnyShapeStyle(.primary) : AnyShapeStyle(.tertiary)
        let fill: AnyShapeStyle =
            day.isToday
            ? AnyShapeStyle(Core.ItemState.failed.color)
            : day.isChosen ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear)
        return VStack(spacing: 2) {
            Text("\(day.number)").font(.system(size: 12)).monospacedDigit().foregroundStyle(number)
                .frame(width: 22, height: 22).background(fill, in: Circle())
                .overlay { if day.isChosen { Circle().inset(by: -1).stroke(Color.accentColor, lineWidth: 1.5) } }
            Circle().fill(day.hasReminder ? Core.ItemState.needsYou.color : .clear).frame(width: 4, height: 4)
        }
        .frame(maxWidth: .infinity, minHeight: 30)
        .contentShape(Rectangle()).lit().onClick { act(.day(day.id)) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(day.id.formatted(date: .complete, time: .omitted))
        .accessibilityValue(day.hasReminder ? "Has a reminder" : "")
        .accessibilityAddTraits(day.isChosen ? [.isButton, .isSelected] : .isButton)
    }
}

private struct RemindedTabFacts: View {
    let tab: MissionControl.RemindedTab
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(tab.name).font(.system(size: 19, weight: .bold)).fixedSize(horizontal: false, vertical: true)
            Text(tab.place).foregroundStyle(.secondary).padding(.top, 4)
            HStack(spacing: 8) {
                Chip(words: tab.does, color: tab.claude.color)
                Chip(words: tab.due, color: (tab.isOverdue ? Core.ItemState.failed : .needsYou).color)
            }
            .padding(.top, 12)
            if !tab.note.isEmpty { Panel(title: "Remind Me To", words: AttributedString(tab.note)) }
            if let reply = tab.lastTurn, !reply.isEmpty { Panel(title: "Its Last Turn", words: marked(reply)) }
            HStack(spacing: 8) {
                WideButton(words: "Go to Tab \(tab.number)", isMain: true) { act(.goTo(tab.id)) }
                WideButton(words: "Change…", isMain: false) { act(.changeReminder) }
            }
            .padding(.top, 14)
        }
    }
}

/// What stands there on a day with no reminder.
private struct DayWithout: View {
    let day: String
    let act: (MissionControlView.Act) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(day).font(.system(size: 19, weight: .bold))
            Text("No reminder this day").foregroundStyle(.secondary).padding(.top, 4)
            WideButton(words: "Remind Me About a Tab…", isMain: false) { act(.remindOnDay) }.padding(.top, 14)
        }
    }
}

private struct Chip: View {
    let words: String
    let color: Color

    var body: some View {
        Text(words).font(.system(size: 11, weight: .semibold)).foregroundStyle(color).lineLimit(1)
            .padding(.horizontal, 8).frame(height: 20).background(.quaternary, in: Capsule())
    }
}

private struct Panel: View {
    let title: String
    let words: AttributedString

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
            LinkedText(words).lineSpacing(3).fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 14).padding(.vertical, 11)
                .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
                .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(.separator) }
        }
        .padding(.top, 16)
    }
}

/// A Claude's words, which are Markdown, where a reminder's are as typed.
private func marked(_ words: String) -> AttributedString {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    return (try? AttributedString(markdown: words, options: options)) ?? AttributedString(words)
}

private struct WideButton: View {
    let words: String
    let isMain: Bool
    let press: () -> Void

    var body: some View {
        Button(action: press) {
            Text(words).fontWeight(.medium).lineLimit(1).foregroundStyle(isMain ? .white : .primary)
                .padding(.horizontal, 16).frame(height: 28)
                .background(
                    isMain ? AnyShapeStyle(Color.accentColor) : AnyShapeStyle(.quaternary),
                    in: RoundedRectangle(cornerRadius: 7))
        }
        .buttonStyle(Bare()).focusable(false).lit()
    }
}

extension Core.ClaudeState {
    fileprivate var color: Color {
        switch self {
        case .waiting: Core.ItemState.needsYou.color
        case .done: Core.ItemState.passed.color
        case .working, .background: .accentColor
        case .idle: .secondary
        }
    }
}
