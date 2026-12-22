// visionOS gives applications no camera to read codes with, except under an
// enterprise licence.
#if !os(visionOS)
    import AVFoundation
    import SwiftUI

    /// Reads an invitation from the QR code on another screen.
    struct CodeScanner: View {
        @Environment(\.dismiss) private var dismiss
        @Environment(\.openURL) private var openURL
        let found: (String) -> Void

        private enum Access { case unknown, granted, denied, missing }

        @State private var access = Access.unknown
        @State private var reader = InvitationReader()
        @State private var outcome: InvitationReader.Outcome?
        @State private var finished = false

        var body: some View {
            NavigationStack {
                Group {
                    switch access {
                    case .unknown:
                        ProgressView()
                    case .granted:
                        CameraPreview(read: read)
                            .ignoresSafeArea(edges: .bottom)
                            .overlay(alignment: .bottom) { hint }
                    case .denied:
                        ContentUnavailableView {
                            Label("AiRC can't use the camera", systemImage: "camera")
                        } description: {
                            Text("Allow it in Settings, or paste the invitation.")
                        } actions: {
                            Button("Open Settings") {
                                if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                            }
                        }
                    case .missing:
                        ContentUnavailableView(
                            "No camera", systemImage: "camera",
                            description: Text("Paste the invitation instead."))
                    }
                }
                .navigationTitle("Scan QR Code")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { dismiss() }
                    }
                }
            }
            .task {
                if AVCaptureDevice.default(for: .video) == nil {
                    access = .missing
                } else {
                    access = await AVCaptureDevice.requestAccess(for: .video) ? .granted : .denied
                }
            }
        }

        private var hint: some View {
            Group {
                switch outcome {
                case .partial(let read, let count):
                    ProgressView(value: Double(read), total: Double(count)) {
                        Text("Hold still: \(read) of \(count) parts read")
                    }
                case .unrelated:
                    Text("This is not an AiRC invitation.")
                default:
                    Text("Point the camera at the invitation code.")
                }
            }
            .padding()
            .frame(maxWidth: 420)
            .background(.regularMaterial, in: .rect(cornerRadius: 16))
            .padding()
        }

        private func read(_ text: String) {
            guard !finished else { return }
            let next = reader.read(text)
            if case .invitation(let invitation) = next {
                finished = true
                found(invitation)
                dismiss()
            } else if next != outcome {
                outcome = next
            }
        }
    }

    private struct CameraPreview: UIViewRepresentable {
        let read: (String) -> Void

        func makeCoordinator() -> Camera { Camera() }

        func makeUIView(context: Context) -> PreviewView {
            let view = PreviewView()
            view.preview.videoGravity = .resizeAspectFill
            view.preview.session = context.coordinator.session
            context.coordinator.start()
            return view
        }

        func updateUIView(_ view: PreviewView, context: Context) {
            context.coordinator.read = read
        }

        static func dismantleUIView(_ view: PreviewView, coordinator: Camera) {
            coordinator.stop()
        }
    }

    private final class PreviewView: UIView {
        override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }

        var preview: AVCaptureVideoPreviewLayer {
            // `layerClass` makes it so.
            layer as! AVCaptureVideoPreviewLayer
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            guard let connection = preview.connection, let scene = window?.windowScene else { return }
            // The back camera's picture is upright with the device on its side.
            let angle: CGFloat =
                switch scene.interfaceOrientation {
                case .landscapeRight: 0
                case .landscapeLeft: 180
                case .portraitUpsideDown: 270
                default: 90
                }
            if connection.isVideoRotationAngleSupported(angle) { connection.videoRotationAngle = angle }
        }
    }

    private final class Camera: NSObject, AVCaptureMetadataOutputObjectsDelegate, @unchecked Sendable {
        let session = AVCaptureSession()
        /// Used on the main thread only.
        var read: (String) -> Void = { _ in }
        /// Starting and stopping block, so they stay off the main thread.
        private let queue = DispatchQueue(label: "airc.camera")

        func start() {
            queue.async { [self] in
                session.beginConfiguration()
                if session.canSetSessionPreset(.hd1920x1080) { session.sessionPreset = .hd1920x1080 }
                let output = AVCaptureMetadataOutput()
                guard let device = AVCaptureDevice.default(for: .video),
                    let input = try? AVCaptureDeviceInput(device: device),
                    session.canAddInput(input), session.canAddOutput(output)
                else {
                    session.commitConfiguration()
                    return
                }
                session.addInput(input)
                session.addOutput(output)
                output.setMetadataObjectsDelegate(self, queue: .main)
                if output.availableMetadataObjectTypes.contains(.qr) { output.metadataObjectTypes = [.qr] }
                session.commitConfiguration()
                session.startRunning()
            }
        }

        func stop() {
            queue.async { [session] in session.stopRunning() }
        }

        func metadataOutput(
            _ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject],
            from connection: AVCaptureConnection
        ) {
            for case let code as AVMetadataMachineReadableCodeObject in objects {
                if let text = code.stringValue { read(text) }
            }
        }
    }
#endif
