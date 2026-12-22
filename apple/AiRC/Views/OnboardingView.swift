import SwiftUI

struct OnboardingView: View {
    @Environment(AppModel.self) private var app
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

            Section {
                Button(action: create) {
                    Group {
                        if creating { ProgressView() } else { Text("Get Started") }
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .disabled(trimmed.isEmpty || creating)
            }
            .listRowBackground(Color.clear)
            .listRowInsets(EdgeInsets())
        }
        .frame(maxWidth: 560)
        .frame(maxWidth: .infinity)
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
