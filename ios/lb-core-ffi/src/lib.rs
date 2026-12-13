// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! lb-core for Swift (docs/ios-ui.md): plain functions over lb-core's rules, exported through
//! UniFFI. The Swift module is `LBCore`; `ios/scripts/build-core.sh` builds it. Keep these thin:
//! a rule belongs in lb-core, where every platform shares it, and this only hands it on.

uniffi::setup_scaffolding!();

/// `url` without its tracking parameters, or `None` when it has none (lb-core
/// `tracking_params::strip_tracking_params`).
#[uniffi::export]
pub fn strip_tracking_params(url: String) -> Option<String> {
    lb_core::tracking_params::strip_tracking_params(&url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tracking_params() {
        assert_eq!(
            strip_tracking_params("https://example.com/?utm_source=x&q=1".into()),
            Some("https://example.com/?q=1".into())
        );
    }

    #[test]
    fn leaves_an_address_without_them() {
        assert_eq!(
            strip_tracking_params("https://example.com/?q=1".into()),
            None
        );
    }
}
