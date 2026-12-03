// QR codes for 同步: drawing one (modules from the Rust core, so every platform draws the
// same code) and scanning one with the camera (AVFoundation, works on every iOS 16 device).
import AVFoundation
import SwiftUI
import UIKit
import ZspFFI

/// `text` as a crisp black-on-white QR code with a 4-module quiet zone.
struct QRCodeImage: View {
    let text: String

    var body: some View {
        if let img = Self.image(for: text) {
            Image(decorative: img, scale: 1)
                .resizable()
                .interpolation(.none)
                .aspectRatio(1, contentMode: .fit)
                .accessibilityLabel("QR code")
        }
    }

    /// One pixel per module, quiet zone included (scale it up without interpolation).
    static func image(for text: String) -> CGImage? {
        var w: Int32 = 0
        guard let modules = ZspEngine.take(zsp_qr_modules(text, &w)), w > 0 else { return nil }
        let width = Int(w), size = width + 8
        guard modules.utf8.count == width * width else { return nil }
        var px = [UInt8](repeating: 255, count: size * size)
        for (i, m) in modules.utf8.enumerated() where m == UInt8(ascii: "1") {
            px[(i / width + 4) * size + i % width + 4] = 0
        }
        guard let provider = CGDataProvider(data: Data(px) as CFData) else { return nil }
        return CGImage(width: size, height: size, bitsPerComponent: 8, bitsPerPixel: 8, bytesPerRow: size,
                       space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGBitmapInfo(rawValue: 0),
                       provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }
}

/// A sheet with the camera; calls `onScan` once with the first QR code it sees.
struct QRScanSheet: View {
    let title: String
    let hint: String
    let onScan: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var access = AVCaptureDevice.authorizationStatus(for: .video)
    @State private var done = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 16) {
                camera
                Text(hint)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal)
                #if DEBUG
                // the simulator has no camera: paste the QR text instead
                Button("貼上 QR code 文字（測試用）") {
                    if let s = UIPasteboard.general.string { found(s) }
                }
                .font(.footnote)
                #endif
                Spacer()
            }
            .padding(.top)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
            }
        }
        .task {
            if access == .notDetermined, AVCaptureDevice.default(for: .video) != nil {
                _ = await AVCaptureDevice.requestAccess(for: .video)
                access = AVCaptureDevice.authorizationStatus(for: .video)
            }
        }
    }

    @ViewBuilder private var camera: some View {
        Group {
            if AVCaptureDevice.default(for: .video) == nil {
                unavailable("這台裝置沒有可用的相機。")
            } else if access == .authorized {
                CameraScanner { found($0) }
            } else if access == .notDetermined {
                Color.black
            } else {
                VStack(spacing: 12) {
                    unavailable("要掃描 QR code，請允許注音雙拼使用相機。")
                    Button("打開設定") {
                        if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                    }
                }
            }
        }
        .aspectRatio(1, contentMode: .fit)
        .frame(maxWidth: 360)
        .clipShape(RoundedRectangle(cornerRadius: 16))
        .padding(.horizontal)
    }

    private func unavailable(_ text: String) -> some View {
        Text(text)
            .multilineTextAlignment(.center)
            .padding()
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(.secondarySystemBackground))
    }

    private func found(_ text: String) {
        guard !done else { return }
        done = true
        UINotificationFeedbackGenerator().notificationOccurred(.success)
        dismiss()
        onScan(text)
    }
}

/// The camera preview, reporting QR codes.
private struct CameraScanner: UIViewControllerRepresentable {
    let onCode: (String) -> Void

    func makeUIViewController(context: Context) -> ScannerController {
        let c = ScannerController()
        c.onCode = onCode
        return c
    }

    func updateUIViewController(_ c: ScannerController, context: Context) {}
}

final class ScannerController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    var onCode: ((String) -> Void)?
    private let session = AVCaptureSession()
    private var preview: AVCaptureVideoPreviewLayer?
    private let queue = DispatchQueue(label: "im.taiwan.zhuyin.scanner")

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        guard let device = AVCaptureDevice.default(for: .video),
              let input = try? AVCaptureDeviceInput(device: device), session.canAddInput(input) else { return }
        session.addInput(input)
        let output = AVCaptureMetadataOutput()
        guard session.canAddOutput(output) else { return }
        session.addOutput(output)
        output.setMetadataObjectsDelegate(self, queue: .main)
        output.metadataObjectTypes = [.qr]
        let layer = AVCaptureVideoPreviewLayer(session: session)
        layer.videoGravity = .resizeAspectFill
        view.layer.addSublayer(layer)
        preview = layer
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        preview?.frame = view.bounds
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        let s = session
        queue.async { if !s.isRunning { s.startRunning() } }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        let s = session
        queue.async { if s.isRunning { s.stopRunning() } }
    }

    func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject], from connection: AVCaptureConnection) {
        guard let text = objects.compactMap({ ($0 as? AVMetadataMachineReadableCodeObject)?.stringValue }).first,
              let onCode else { return }
        self.onCode = nil // once
        let s = session
        queue.async { s.stopRunning() }
        onCode(text)
    }
}
