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
            HStack(alignment: .bottom, spacing: 8) {
                Menu("Attach", systemImage: "plus") {
                    Button("Photo", systemImage: "photo") { choosesPhoto = true }
                    Button("File", systemImage: "doc") { choosesFile = true }
                }
                .labelStyle(.iconOnly)
                .font(.title3)
                .frame(width: 36, height: 36)
                TextField("Message \(prompt)", text: $conversation.draft, axis: .vertical)
                    .lineLimit(1...8)
                    .focused($focused)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(.quaternary.opacity(0.6), in: .rect(cornerRadius: 18))
                Button(action: send) {
                    if conversation.sending {
                        ProgressView().frame(width: 36, height: 36)
                    } else {
                        Image(systemName: "arrow.up.circle.fill")
                            .font(.system(size: 32))
                            .frame(width: 36, height: 36)
                    }
                }
                .buttonStyle(.borderless)
                .disabled(isEmpty || conversation.sending)
                .keyboardShortcut(.return, modifiers: .command)
                .accessibilityLabel("Send")
            }
        }
        .padding(.horizontal)
        .padding(.vertical, 8)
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
