import SwiftUI

extension Color {
    /// The lavender of AiRC's icon, darker on light backgrounds so that text
    /// in it reads.
    static let brand = Color("Brand")
}

extension View {
    /// The brand colour on controls. Vision Pro keeps the system's own, which
    /// stay readable on glass; the tint would fill every button there.
    func brandTint() -> some View {
        #if os(visionOS)
            self
        #else
            tint(.brand)
        #endif
    }

    /// The main action of a screen, its label readable on the brand colour
    /// in light and dark.
    func mainAction() -> some View {
        #if os(visionOS)
            buttonStyle(.borderedProminent)
        #else
            modifier(MainAction())
        #endif
    }

    /// Highlights a custom button under the eyes or the pointer.
    func highlightsOnHover() -> some View {
        contentShape(.hoverEffect, .rect(cornerRadius: 12))
            .hoverEffect()
    }

    /// Shows the last failed action.
    func reportsProblems(of app: AppModel) -> some View {
        @Bindable var app = app
        return alert(
            "That did not work",
            isPresented: Binding(
                get: { app.problem != nil }, set: { if !$0 { app.problem = nil } })
        ) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(verbatim: app.problem ?? "")
        }
    }
}

#if !os(visionOS)
    private struct MainAction: ViewModifier {
        @Environment(\.isEnabled) private var isEnabled

        func body(content: Content) -> some View {
            content.buttonStyle(.borderedProminent)
                .foregroundStyle(isEnabled ? AnyShapeStyle(Color("OnBrand")) : AnyShapeStyle(.secondary))
        }
    }
#endif

/// Initials on a colour that follows from the identity key.
struct Avatar: View {
    let identity: String
    let name: String
    var isAgent = false
    var size: CGFloat = 36

    private var hue: Double {
        let sum = identity.utf8.reduce(UInt32(2_166_136_261)) { ($0 ^ UInt32($1)) &* 16_777_619 }
        return Double(sum % 360) / 360
    }

    private var initials: String {
        name.split(separator: " ").prefix(2).compactMap(\.first).map(String.init).joined()
            .uppercased()
    }

    var body: some View {
        // Agents are square and people round, as well as badged for
        // VoiceOver, so that kind does not depend on colour.
        let shape = RoundedRectangle(cornerRadius: isAgent ? size * 0.28 : size / 2)
        Text(verbatim: initials)
            .font(.system(size: size * 0.38, weight: .semibold, design: .rounded))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(Color(hue: hue, saturation: 0.5, brightness: 0.55).gradient, in: shape)
            .accessibilityHidden(true)
    }
}

/// A count, hidden at zero.
struct CountBadge: View {
    let count: Int
    var muted = false

    var body: some View {
        if count > 0 {
            Text(count > 99 ? "99+" : "\(count)")
                .font(.caption2.weight(.bold))
                .monospacedDigit()
                .foregroundStyle(muted ? AnyShapeStyle(.secondary) : AnyShapeStyle(Color("OnBrand")))
                .padding(.horizontal, 7)
                .padding(.vertical, 2)
                .background(muted ? AnyShapeStyle(.quaternary) : AnyShapeStyle(Color.brand), in: .capsule)
                .accessibilityLabel("\(count) unread")
        }
    }
}

enum Timestamp {
    static func short(_ date: Date) -> String {
        Calendar.current.isDateInToday(date)
            ? date.formatted(date: .omitted, time: .shortened)
            : date.formatted(.dateTime.day().month(.abbreviated))
    }
}
