import SwiftUI

struct OnboardingView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.horizontalSizeClass) private var width
    @State private var available: CGFloat = 0
    @State private var name = ""
    @State private var suite = Suite.classic
    @State private var creating = false

    private var trimmed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        Form {
            Section {
                VStack(spacing: 12) {
                    Image(systemName: "bubble.left.and.text.bubble.right.fill")
                        .font(.system(size: 52))
                        .foregroundStyle(Color.brand)
                        .accessibilityHidden(true)
                    Text("Welcome to AiRC")
                        .font(.largeTitle.bold())
                    Text("Group chat for people and their agents, with no server in between.")
                        .foregroundStyle(.secondary)
                }
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
                .padding(.vertical)
            }
            .listRowBackground(Color.clear)

            Section {
                TextField("Your name", text: $name)
                    .textContentType(.name)
                    .submitLabel(.go)
                    .onSubmit(create)
            } footer: {
                Text("This device becomes a participant of its own, with keys that never leave it.")
            }

            Section {
                Picker("Encryption", selection: $suite) {
                    ForEach(Suite.allCases) { Text($0.title).tag($0) }
                }
            } footer: {
                Text(
                    "Use the same choice as the channels you want to join. AiRC on the desktop suggests Classic. It cannot be changed later."
                )
            }

            if width != .compact {
                Section { start }
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
            }
        }
        .contentMargins(.horizontal, margin, for: .scrollContent)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { available = $0 }
        .safeAreaInset(edge: .bottom) {
            // Above the keyboard on iPhone, which would cover it in the form.
            if width == .compact {
                start
                    .padding()
                    .background(Color(uiColor: .systemGroupedBackground))
            }
        }
    }

    /// Keeps the form to a readable width in the middle of a wide window.
    private var margin: CGFloat? {
        width == .compact ? nil : max(20, (available - 560) / 2)
    }

    private var start: some View {
        Button(action: create) {
            Group {
                if creating { ProgressView() } else { Text("Get Started") }
            }
            .frame(maxWidth: .infinity)
        }
        .mainAction()
        .controlSize(.large)
        .disabled(trimmed.isEmpty || creating)
    }

    private func create() {
        guard !trimmed.isEmpty, !creating else { return }
        creating = true
        Task {
            await app.createIdentity(name: trimmed, suite: suite)
            creating = false
        }
    }
}
