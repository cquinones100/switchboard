import SwiftUI
import SwitchboardKit

/// What an action came to, and the app's own jobs under way, at the bottom of
/// the window for a while. It takes no keys.
struct Said: Equatable {
    struct Line: Equatable {
        let words: String
        let isWrong: Bool
    }

    var jobs: [Core.Job] = []
    var line: Line?

    var isEmpty: Bool { jobs.isEmpty && line == nil }
}

struct SaidView: View {
    let said: Said
    let dismiss: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(said.jobs) { job in
                HStack(spacing: 8) {
                    if let progress = job.progress, progress.of > 0 {
                        ProgressView(value: Double(min(progress.done, progress.of)), total: Double(progress.of))
                            .frame(width: 60)
                    } else {
                        ProgressView().controlSize(.small)
                    }
                    Text(job.words)
                    Text(job.step).foregroundStyle(.secondary)
                }
            }
            if let line = said.line {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    if line.isWrong {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(Color(nsColor: .systemRed))
                    }
                    Text(line.words.withMacKeys).fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .font(.system(size: 13))
        .padding(.horizontal, 16)
        .padding(.vertical, 11)
        .frame(maxWidth: 460)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 11))
        .overlay(RoundedRectangle(cornerRadius: 11).strokeBorder(.separator))
        .contentShape(Rectangle()).onTapGesture(perform: dismiss)
        // The jobs stay until they are done.
        .pointed(when: said.line != nil)
    }
}
