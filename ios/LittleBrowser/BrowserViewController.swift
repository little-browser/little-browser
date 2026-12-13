// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import LBCore
import LBRules
import UIKit
import WebKit

/// The browser window's one page and the address bar below it, at the bottom where the thumb is
/// (docs/ux.md §10). The phone shell and the iPad sidebar replace it (docs/ios-ui.md, "Order of
/// work").
final class BrowserViewController: UIViewController, UITextFieldDelegate {
    let webView = WKWebView(frame: .zero, configuration: WKWebViewConfiguration())
    let addressField = UITextField()

    /// The page to open for text typed in the address bar, without its tracking parameters
    /// (lb-core), or nil: a search waits for the first run's search engine choice (docs/ux.md §12).
    static func destination(for text: String) -> URL? {
        guard case .address(let url) = AddressInput.parse(text) else {
            return nil
        }
        guard let stripped = stripTrackingParams(url: url.absoluteString) else {
            return url
        }
        return URL(string: stripped) ?? url
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground

        addressField.borderStyle = .roundedRect
        addressField.placeholder = String(localized: "Search or address")
        addressField.keyboardType = .webSearch
        addressField.autocapitalizationType = .none
        addressField.autocorrectionType = .no
        addressField.returnKeyType = .go
        addressField.clearButtonMode = .whileEditing
        addressField.accessibilityIdentifier = "address"
        addressField.delegate = self

        for subview in [webView, addressField] as [UIView] {
            subview.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(subview)
        }
        let guide = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            webView.topAnchor.constraint(equalTo: guide.topAnchor),
            webView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            webView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            webView.bottomAnchor.constraint(equalTo: addressField.topAnchor, constant: -8),
            addressField.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 12),
            addressField.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -12),
            addressField.heightAnchor.constraint(equalToConstant: 44),
            addressField.bottomAnchor.constraint(
                equalTo: view.keyboardLayoutGuide.topAnchor, constant: -8),
        ])
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        guard let url = Self.destination(for: textField.text ?? "") else {
            return false
        }
        textField.text = url.absoluteString
        textField.resignFirstResponder()
        webView.load(URLRequest(url: url))
        return true
    }
}
