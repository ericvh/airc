import Foundation
import Security

/// The state directory and the secret that seals the keys in it. Both stay
/// on this device: a restored copy of an identity would sign the same log
/// positions twice, so neither goes into a backup.
enum Vault {
    private static let service = "io.github.hugoferreira.airc.keys"
    private static let account = "passphrase"

    static func directory() throws -> URL {
        let support = try FileManager.default.url(
            for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        var directory = support.appending(path: "airc", directoryHint: .isDirectory)
        // Background refresh reads the files while the device is locked.
        try FileManager.default.createDirectory(
            at: directory, withIntermediateDirectories: true,
            attributes: [
                .posixPermissions: 0o700,
                .protectionKey: FileProtectionType.completeUntilFirstUserAuthentication,
            ])
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try directory.setResourceValues(values)
        return directory
    }

    static func passphrase() throws -> String {
        var query = item
        query[kSecReturnData as String] = true
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        guard status == errSecSuccess, let data = found as? Data else {
            throw failure(status)
        }
        return String(decoding: data, as: UTF8.self)
    }

    /// Stores a fresh random passphrase and returns it.
    static func createPassphrase() throws -> String {
        var bytes = [UInt8](repeating: 0, count: 32)
        let random = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        guard random == errSecSuccess else { throw failure(random) }
        let passphrase = Data(bytes).hex
        // Left behind when the application was deleted: the keychain
        // outlives it, the sealed keys do not.
        SecItemDelete(item as CFDictionary)
        var query = item
        query[kSecValueData as String] = Data(passphrase.utf8)
        query[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(query as CFDictionary, nil)
        guard status == errSecSuccess else { throw failure(status) }
        return passphrase
    }

    private static var item: [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }

    private static func failure(_ status: OSStatus) -> AircError {
        let reason = SecCopyErrorMessageString(status, nil) as String? ?? "error \(status)"
        return AircError(code: "keychain", message: "the keychain failed: \(reason)", retryable: true)
    }
}
