import PhotosUI
import SwiftUI

struct Composer: View {
    @Environment(AppModel.self) private var app
    @Bindable var conversation: Conversation
    let prompt: String

    @State private var photo: PhotosPickerItem?
    @State private var choosesPhoto = false
    @State private var choosesFile = false
    @FocusState private var focused: Bool

    #if os(visionOS)
        /// Recessed, as system fields are: a light fill does not show on glass.
        private static let field = Color.black.opacity(0.25)
        /// Clear of the rounded corners of the window.
        private static let bottom: CGFloat = 20
        private static let alignment = VerticalAlignment.center
    #else
        private static let field = Color.secondary.opacity(0.14)
        private static let bottom: CGFloat = 8
        private static let alignment = VerticalAlignment.bottom
    #endif

    private var isEmpty: Bool {
        conversation.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Members whose names continue the `@` word at the end of the draft.
    private var suggestions: [Member] {
        guard let word = conversation.draft.split(separator: " ", omittingEmptySubsequences: false).last?
            .split(separator: "\n", omittingEmptySubsequences: false).last, word.hasPrefix("@")
        else { return [] }
        let typed = word.dropFirst()
        return conversation.members
            .filter { !$0.me }
            .filter {
                typed.isEmpty
                    || app.name(of: $0.identity).range(
                        of: typed, options: [.anchored, .caseInsensitive, .diacriticInsensitive]) != nil
            }
            .prefix(5)
            .map { $0 }
    }

    var body: some View {
        VStack(spacing: 8) {
            if !suggestions.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack {
                        ForEach(suggestions) { member in
                            Button("@\(app.name(of: member.identity))") { complete(member) }
                                .buttonStyle(.bordered)
                                .buttonBorderShape(.capsule)
                        }
                    }
                }
            }
            HStack(alignment: Self.alignment, spacing: 8) {
                Menu("Attach", systemImage: "plus") {
                    Button("Photo", systemImage: "photo") { choosesPhoto = true }
                    Button("File", systemImage: "doc") { choosesFile = true }
                }
                .labelStyle(.iconOnly)
                .font(.title3)
                .frame(width: 36, height: 36)
                TextField(prompt, text: $conversation.draft, axis: .vertical)
                    .lineLimit(1...8)
                    .focused($focused)
                    .accessibilityIdentifier("composer")
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(Self.field, in: .rect(cornerRadius: 18))
                Button(action: send) {
                    if conversation.sending {
                        ProgressView().frame(width: 36, height: 36)
                    } else {
                        #if os(visionOS)
                            Image(systemName: "arrow.up").fontWeight(.semibold)
                                // The system dims it out of sight while disabled.
                                .foregroundStyle(.white.opacity(isEmpty ? 0.6 : 1))
                        #else
                            Image(systemName: "arrow.up.circle.fill")
                                .font(.system(size: 32))
                                .frame(width: 36, height: 36)
                        #endif
                    }
                }
                #if os(visionOS)
                    // A filled symbol fades into the glass while disabled.
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.circle)
                #else
                    .buttonStyle(.borderless)
                #endif
                .disabled(isEmpty || conversation.sending)
                .keyboardShortcut(.return, modifiers: .command)
                .accessibilityLabel("Send")
            }
        }
        .padding(.horizontal)
        .padding(.top, 8)
        .padding(.bottom, Self.bottom)
        .frame(maxWidth: 820)
        .frame(maxWidth: .infinity)
        .background(.bar)
        .photosPicker(isPresented: $choosesPhoto, selection: $photo, matching: .images)
        .onChange(of: photo) { _, item in
            guard let item else { return }
            photo = nil
            Task {
                do {
                    guard let data = try await item.loadTransferable(type: Data.self) else { return }
                    await conversation.attach(try OutgoingFile.photo(data))
                } catch {
                    app.report(error)
                }
            }
        }
        .fileImporter(isPresented: $choosesFile, allowedContentTypes: [.item]) { result in
            Task {
                do {
                    await conversation.attach(try OutgoingFile.file(at: result.get()))
                } catch {
                    app.report(error)
                }
            }
        }
    }

    private func send() {
        Task { await conversation.send() }
    }

    private func complete(_ member: Member) {
        guard let at = conversation.draft.lastIndex(of: "@") else { return }
        conversation.draft.replaceSubrange(at..., with: "@\(app.name(of: member.identity)) ")
        focused = true
    }
}
