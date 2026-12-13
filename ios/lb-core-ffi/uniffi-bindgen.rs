// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! UniFFI's binding generator, built at the version the crate uses; `ios/scripts/build-core.sh`
//! runs it to write the Swift.

fn main() {
    uniffi::uniffi_bindgen_main()
}
