// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_MEDIA_WIDEVINE_DEMO_H_
#define LB_BROWSER_MEDIA_WIDEVINE_DEMO_H_

class BrowserWindowInterface;

namespace lb {

// --lb-sidebar-demo=widevine (needs the network): in the active tab, example.com asks for
// Widevine (navigator.requestMediaKeySystemAccess('com.widevine.alpha') and MediaKeys from it),
// which starts the CDM's process and loads the CDM in it. On macOS that process has to be the
// helper without library validation (lb/browser/media/cdm_helper.h), which the demo checks by the
// process's executable: MediaKeys alone would come from any helper in a build that isn't signed
// with the hardened runtime. Asked again every few seconds while it fails, since on a fresh
// profile the component updater is still fetching the CDM. Logs "lb demo: widevine PASS ..." or
// "... FAIL ...".
void RunWidevineDemo(BrowserWindowInterface* browser);

}  // namespace lb

#endif  // LB_BROWSER_MEDIA_WIDEVINE_DEMO_H_
