// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import Foundation
import Testing

@testable import LBRules

@Suite struct AddressInputTests {
    private func address(_ text: String) -> String? {
        if case .address(let url) = AddressInput.parse(text) {
            return url.absoluteString
        }
        return nil
    }

    @Test func emptyOrBlankIsNothing() {
        #expect(AddressInput.parse("") == .empty)
        #expect(AddressInput.parse("  \n") == .empty)
    }

    @Test func webAddressesOpenAsTheyAre() {
        #expect(address("https://example.com/a?b=1#c") == "https://example.com/a?b=1#c")
        #expect(address("http://example.com") == "http://example.com")
        #expect(address("HTTPS://Example.com") == "HTTPS://Example.com")
    }

    @Test func typedTextIsTrimmed() {
        #expect(address("  https://example.com  ") == "https://example.com")
    }

    @Test func bareHostsOpenOverHttps() {
        #expect(address("example.com") == "https://example.com")
        #expect(address("www.example.co.uk/path?q=1") == "https://www.example.co.uk/path?q=1")
        #expect(address("my-site.example") == "https://my-site.example")
        #expect(address("example.com:8443/x") == "https://example.com:8443/x")
    }

    @Test func localHostsOpenOverHttp() {
        #expect(address("localhost") == "http://localhost")
        #expect(address("localhost:3000") == "http://localhost:3000")
        #expect(address("app.localhost/a") == "http://app.localhost/a")
        #expect(address("192.168.1.1") == "http://192.168.1.1")
        #expect(address("127.0.0.1:8080/") == "http://127.0.0.1:8080/")
    }

    @Test func wordsAreSearches() {
        #expect(AddressInput.parse("little browser") == .search("little browser"))
        #expect(AddressInput.parse("weather") == .search("weather"))
        #expect(AddressInput.parse("example.com is down") == .search("example.com is down"))
    }

    @Test func notQuiteHostsAreSearches() {
        #expect(AddressInput.parse("3.14") == .search("3.14"))
        #expect(AddressInput.parse("example.c") == .search("example.c"))
        #expect(AddressInput.parse("-bad.com") == .search("-bad.com"))
        #expect(AddressInput.parse("a..com") == .search("a..com"))
        #expect(AddressInput.parse("999.1.1.1") == .search("999.1.1.1"))
        #expect(AddressInput.parse("example.com:99999") == .search("example.com:99999"))
    }

    @Test func aURLInThePathOrQueryStillOpens() {
        #expect(
            address("localhost:3000/login?next=http://localhost:3000/")
                == "http://localhost:3000/login?next=http://localhost:3000/")
        #expect(
            address("example.com:8443/a?u=https://b.example")
                == "https://example.com:8443/a?u=https://b.example")
        #expect(address("example.com/?url=https://a.com") == "https://example.com/?url=https://a.com")
    }

    @Test func aUserNameMakesASearch() {
        // Typed without a scheme, what looks like the host would be a user name.
        #expect(AddressInput.parse("1.1.1.1:pass@example.com") == .search("1.1.1.1:pass@example.com"))
        #expect(AddressInput.parse("127.0.0.1:1@evil.com") == .search("127.0.0.1:1@evil.com"))
        #expect(AddressInput.parse("a@example.com") == .search("a@example.com"))
    }

    @Test func everyPortIsChecked() {
        #expect(AddressInput.parse("192.168.1.1:99999") == .search("192.168.1.1:99999"))
        #expect(AddressInput.parse("127.0.0.1:0") == .search("127.0.0.1:0"))
        #expect(AddressInput.parse("localhost:+80") == .search("localhost:+80"))
        #expect(AddressInput.parse("localhost:") == .search("localhost:"))
        #expect(address("192.168.1.1:65535") == "http://192.168.1.1:65535")
    }

    @Test func octetsAreDigitsOnly() {
        #expect(AddressInput.parse("+1.+2.+3.+4") == .search("+1.+2.+3.+4"))
        #expect(AddressInput.parse("-0.0.0.0") == .search("-0.0.0.0"))
        #expect(AddressInput.parse("1.2.3.4567") == .search("1.2.3.4567"))
        #expect(address("0.0.0.0") == "http://0.0.0.0")
    }

    @Test func otherScriptsNeedATopLevelDomainOfTheirOwn() {
        #expect(AddressInput.parse("vue.js教程") == .search("vue.js教程"))
        #expect(address("пример.рф") == "https://xn--e1afmkfd.xn--p1ai")
        #expect(address("xn--e1afmkfd.xn--p1ai") == "https://xn--e1afmkfd.xn--p1ai")
        #expect(address("bücher.de") != nil)
        #expect(AddressInput.parse("example.xn--") == .search("example.xn--"))
        #expect(AddressInput.parse("example.１２") == .search("example.１２"))
    }

    @Test func ipv6AndTrailingDotsAreSearchesWithoutAScheme() {
        #expect(AddressInput.parse("[::1]:8080") == .search("[::1]:8080"))
        #expect(AddressInput.parse("example.com.") == .search("example.com."))
        #expect(address("http://[::1]:8080/") == "http://[::1]:8080/")
    }

    @Test func otherSchemesAreSearches() {
        #expect(AddressInput.parse("javascript:alert(1)") == .search("javascript:alert(1)"))
        #expect(AddressInput.parse("file:///etc/hosts") == .search("file:///etc/hosts"))
        #expect(AddressInput.parse("ftp://example.com") == .search("ftp://example.com"))
        #expect(AddressInput.parse("mailto:a@example.com") == .search("mailto:a@example.com"))
        #expect(AddressInput.parse("https://") == .search("https://"))
    }
}
