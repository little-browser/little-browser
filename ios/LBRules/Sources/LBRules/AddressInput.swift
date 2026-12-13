// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import Foundation

/// What text typed in the address bar means: a web address to open, or words to search for.
/// Chromium's omnibox decides this on the other platforms; WebKit has nothing like it.
public enum AddressInput: Equatable, Sendable {
    case address(URL)
    case search(String)
    case empty

    /// Reads typed text. An http or https address opens as it is; a bare host, with or without a
    /// port and a path (`example.com/a`), opens over HTTPS, but `localhost` and IPv4 addresses
    /// over HTTP, since they rarely have a certificate. Anything else is a search: other schemes
    /// (`javascript:`, `file:`), a bare address with a user name (`a@example.com`), a port out of
    /// range, IPv6 addresses typed without a scheme.
    public static func parse(_ text: String) -> AddressInput {
        let typed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if typed.isEmpty {
            return .empty
        }
        if typed.contains(where: \.isWhitespace) {
            return .search(typed)
        }
        if let url = URL(string: typed), let scheme = url.scheme?.lowercased() {
            if ["http", "https"].contains(scheme), url.host?.isEmpty == false {
                return .address(url)
            }
            // `example.com:8080` reads as a URL whose scheme is `example.com`; anything with
            // `scheme://`, or a scheme that isn't a host, is not a bare address.
            let rest = typed.dropFirst(scheme.count + 1)
            if rest.hasPrefix("//") || authority(of: typed) == nil {
                return .search(typed)
            }
        }
        guard let (host, _) = authority(of: typed) else {
            return .search(typed)
        }
        let scheme: String
        if isLocal(host) {
            scheme = "http"
        } else if isDomain(host) {
            scheme = "https"
        } else {
            return .search(typed)
        }
        guard let url = URL(string: "\(scheme)://\(typed)") else {
            return .search(typed)
        }
        return .address(url)
    }

    /// The lowercased host and the port of a bare address, from what comes before its path, query
    /// or fragment, or nil when that isn't a host with an optional port from 1 to 65535: it has a
    /// user name (`@`), a bad port, or more than one colon.
    static func authority(of typed: String) -> (host: String, port: Int?)? {
        let authority = typed.prefix { !"/?#".contains($0) }
        if authority.contains("@") {
            return nil
        }
        let parts = authority.split(separator: ":", omittingEmptySubsequences: false)
        guard parts.count <= 2, let host = parts.first, !host.isEmpty else {
            return nil
        }
        guard parts.count == 2 else {
            return (host.lowercased(), nil)
        }
        let digits = parts[1]
        guard !digits.isEmpty, digits.count <= 5, digits.allSatisfy(isASCIIDigit),
            let port = Int(digits), (1...65535).contains(port)
        else {
            return nil
        }
        return (host.lowercased(), port)
    }

    /// `localhost`, a name under it, or an IPv4 address: four numbers from 0 to 255.
    static func isLocal(_ host: String) -> Bool {
        if host == "localhost" || host.hasSuffix(".localhost") {
            return true
        }
        let octets = host.split(separator: ".", omittingEmptySubsequences: false)
        return octets.count == 4
            && octets.allSatisfy { octet in
                (1...3).contains(octet.count) && octet.allSatisfy(isASCIIDigit)
                    && Int(octet).map { $0 <= 255 } == true
            }
    }

    /// Dot-separated labels of letters, digits and hyphens, not starting or ending with a hyphen,
    /// ending in a top-level domain: two or more ASCII letters, two or more letters of another
    /// script (`рф`), or its punycode form (`xn--p1ai`). A top-level domain mixing ASCII and other
    /// letters (`js教程`) is not one.
    static func isDomain(_ host: String) -> Bool {
        let labels = host.split(separator: ".", omittingEmptySubsequences: false)
        guard labels.count >= 2, let tld = labels.last, isTopLevelDomain(tld) else {
            return false
        }
        return labels.allSatisfy { label in
            !label.isEmpty && !label.hasPrefix("-") && !label.hasSuffix("-")
                && label.allSatisfy { $0.isLetter || isASCIIDigit($0) || $0 == "-" }
        }
    }

    static func isTopLevelDomain(_ tld: Substring) -> Bool {
        if tld.hasPrefix("xn--") {
            return tld.count > 4 && tld.allSatisfy { isASCIIAlphanumeric($0) || $0 == "-" }
        }
        guard tld.count >= 2 else {
            return false
        }
        return tld.allSatisfy { $0.isASCII && $0.isLetter }
            || tld.allSatisfy { !$0.isASCII && $0.isLetter }
    }

    static func isASCIIDigit(_ character: Character) -> Bool {
        character.isASCII && character.isNumber
    }

    static func isASCIIAlphanumeric(_ character: Character) -> Bool {
        character.isASCII && (character.isLetter || character.isNumber)
    }
}
