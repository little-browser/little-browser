# Widevine CDM licence — the castLabs route (desktop)

> Status: **asked castLabs for terms**; Google's Widevine team answers requests for a
> Chromium-based browser by referring them to castLabs, its 3PL partner (§2.1).
> Widevine support is compiled into the desktop build (`enable_widevine = true` in
> `desktop/args/common.gn`) and no CDM ships with it. The browser downloads the CDM from Google at
> startup through Chromium's component updater, which fetches nothing else
> (`desktop/patches/lb/update-checks.patch`), and keeps it up to date.
> Until a licence exists, the build has no licensed or VMP-signed CDM host.
> Route: **castLabs (3pl@castlabs.com) certifies and VMP-signs our builds**, as an individual
> developer; cost is the deciding question (§7).
>
> Safe Browsing access is a separate, cross-referenced request: [safe-browsing.md](safe-browsing.md).
>
> Android and iOS need none of this: they use the OS's DRM (MediaDrm / FairPlay via WebKit).

**Open-source note.** The CDM is a closed Google binary and is **never** committed here. The signed
licence agreement, VMP certificates, private keys, signing passphrases and any Google correspondence
stay **out of this repository** (keep them in a private store, see §6). Forks must apply for their
own licence; our certificates don't cover their builds.

---

## 1. What we need (and why)

| # | Item | What it is | Platforms |
|---|---|---|---|
| 1 | **Widevine licence agreement** with Google | Contract that permits a product to integrate and distribute the Widevine client (the CDM). Google says one is required, and charges no fee. | All desktop |
| 2 | **VMP signing** (Verified Media Path) | Google-issued certificates let us produce `.sig` files for our browser binaries. The CDM checks these files to verify it runs inside an approved, unmodified host. Without them, many services refuse to issue a licence, so nothing plays. | **Windows, macOS** only. The Linux CDM does not support VMP. |
| 3 | **CDM delivery** | Chromium downloads the CDM as a *component* through the component updater and keeps it updated. Our build keeps that path for the CDM alone: downloaded at startup, then checked for updates every few hours. | All desktop |

What a **browser** needs differs from a **streaming service**. A streaming service needs a
*licence server* (Google's Cloud License Service or the License Server SDK) to issue content keys.
We don't. We only need the **client side**: permission to ship a host for the CDM, plus a VMP
signature on that host. The websites run their own licence servers.

Expected quality: Chrome-class desktop browsers use **software-only DRM** (Widevine L3). Services
typically cap that at about 720p–1080p; 4K usually needs hardware DRM. Don't promise more than Chrome
gets. *(Widely reported; not stated on the official pages we read.)*

---

## 2. Facts: confirmed vs reported

### 2.1 Confirmed in official Google/Widevine sources or Chromium source

- **A licence agreement is required, and it is free.** The Widevine overview says "A license
  agreement is required for the use of Widevine products or services." It also says Widevine
  "does not assess any fee". [W1]
- **Chromium and desktop Chrome are supported client platforms.** The platform table lists Chrome
  Browser (Windows, Mac OS X, Linux) and Chromium Browser. [W1]
- **How to make contact.** The official support page says to reach Widevine via www.widevine.com →
  *Contact*. New inquiries use **General Questions**; existing licensees use *Support*. One listed
  reason for contact is "To start and complete a licensing agreement." Requests are answered in
  order, on business days (US Pacific time). [W2] [W3]
- **Alternative address.** The published Mobile licence text says that for "a different purpose",
  contact **widevine@google.com**. [W4] That page's agreement covers mobile devices only, so it is
  *not* our agreement. It's only a useful address.
- **Documentation is gated.** "Available documentation is contingent upon licensing Widevine." So
  the technical integration details (VMP tooling, robustness rules for browsers) arrive only after
  signing. [W1]
- **Google refers Chromium-based browsers to castLabs.** Its answer to our request through the
  widevine.com form: visit the 3PL page and reach out to castLabs for a Chromium-based browser. [W5]
- **Widevine 3PL programme.** Google authorises third-party partners to help with implementation
  and approval. The partner list includes **castLabs** (3pl@castlabs.com), Irdeto and others. The
  page is written for device integration. [W5]
- **Chromium source supports exactly our model.**
  - `widevine.gni`: on Windows, macOS and Linux the CDM is built as a **component**
    (`enable_widevine_cdm_component`). Bundling it is on by default only for Chrome-branded builds.
  - `BUILD.gn`: the `.sig` signature files are produced only for **Windows and macOS** (host
    verification), using `signature_generator.py` in official builds.
  - `README.chromium`: the CDM licence is "Commercial" and points integrators to widevine.com. [C1–C3]

### 2.2 Stated by castLabs (a Google 3PL partner; vendor claims)

- Google selected castLabs as a 3PL partner to "certify Widevine CDM implementations and sign VMP
  certificates on their behalf". Their supported browser frameworks are Chromium, Electron and
  Firefox. The service includes a CDM compliance audit followed by VMP signing. They describe it as
  "low-cost", without published prices. [K1]
- Signing order matters. On **macOS**, VMP-sign **before** Apple code signing. On **Windows**,
  VMP-sign **after** Authenticode signing, "or things will break". [K2]
- The Linux CDM does not support VMP, so Linux builds need no VMP signature. [K2]
- After a licence agreement, the applicant is asked for **CSRs** (certificate signing requests) for a
  **development** and a **production** VMP certificate, which Google signs. [K2, as quoted in R2]
- Custom Chromium forks are signed with separate, 3PL-specific certificates after a code audit, and
  come with "additional contractual concerns and costs". [K2] [K3]

### 2.3 Reported by other browser makers (experience, not policy)

- **Metastream (2018–2019; individual, MIT-licensed Electron browser).** The developer applied
  through the widevine.com form, which asks for first and last name, company, email, phone, summary
  and description; he wrote "N/A" for company. He got an automated acknowledgement, then no human
  reply for about **10 weeks**, and then only after a contact at another browser vendor nudged
  Widevine. Google first pointed him to the castLabs Electron build. Then it asked for the company's
  legal name and address, plus the contact's name, title and email. He had no legal entity. After
  about **4 months** in total, Google refused: "we're not supporting an open source solution like
  this." [R1] [R3] [R4]
- **The same author's survey (2020).** He reports that Brave, ElectronPlayer, Fenêtre, Wexond and
  others met delays or refusals. Some applicants got an agreement and then heard nothing more for
  over a year. [R2] The Register reported Brave's 2017 delays, and Electron developers saying it
  "can take months" to get a certificate, passphrase and key. [R4]
- **Brave.** Brave ships Widevine **off until the user accepts a prompt**; ours downloads it at startup, as Chrome does.
  On Windows and macOS the CDM is installed and updated by the component updater. Brave's (now
  deprecated) Linux page says Linux moved to the component too, from Brave 1.20. [R5]
- **Vivaldi.** Users install or refresh Widevine from `vivaldi://components`, which confirms
  component delivery. Vivaldi doesn't say how it got its licence. [R6]
- **Helium (open source, based on ungoogled-chromium, like us).** Its FAQ says Google "restricts
  Widevine licensing to its partners". It says everyone else has to go through third-party partners
  who charge a recurring fee. In October 2026 its developer announced "we're adding drm support …
  soon", without naming a route. [R7] [R8] *Helium is the closest comparable project; watch which
  route it took.*

**Takeaway.** For a Chromium-based browser, Google's route is a 3PL partner: castLabs audits the
build and VMP-signs it, for a fee. Its terms decide whether and when desktop gets DRM.

---

## 3. Checklist

### A. Prerequisites

- [x] **Make the repository public** (GitHub), with README, MPL-2.0 licence, `SECURITY.md` and
      design docs.
- [x] **Publish a downloadable release** on https://littlebrowser.app (its `/downloads`
      page, from `releases.json`): the public beta.
- [x] **Put a simple project page live at https://littlebrowser.app** describing Little Browser
      and linking to the repository. The application cites this URL, so it must load before you send.
- [ ] **Check the sending mailbox**, eugen.kozynin@littlebrowser.app: it receives mail, and a test
      message to an outside address passes SPF, DKIM and DMARC.
- [x] **macOS code signing**: Developer ID, notarised.
- [ ] **Windows code signing**: an Authenticode certificate. castLabs will ask how binaries are
      signed and distributed.
- [x] **Have the CDM delivery documented** (design.md §7.12): downloaded from Google at startup
      through the component updater, which fetches nothing else (`lb/update-checks.patch`);
      `desktop/args/common.gn` has `enable_widevine = true`, and
      `desktop/patches/domsub-exclude.txt` keeps the component updater's paths un-substituted.
- [ ] **Have a working build that can load a CDM** (even an unsigned dev build), so you can
      demonstrate it if asked.
- [ ] **Have a security-updates commitment** written down: we follow Chromium stable security
      releases within days (design.md §13). Google will care that the host stays patched.
- [ ] **Consider forming a company later.** Not required now (we ask as an individual), but
      Metastream was asked for a legal entity. If castLabs or Google asks, answer honestly and say
      whether you'd incorporate to sign.

### B. Ask castLabs

- [x] Ask Google's Widevine team (widevine.com form and widevine@google.com). It referred us to
      castLabs.
- [x] Email castLabs (3pl@castlabs.com) for terms (§4.1).
- [ ] **Week 2 with no reply:** follow up on the same thread (§4.2).
- [ ] Send the separate Safe Browsing request ([safe-browsing.md](safe-browsing.md)).

### C. Once castLabs answers

- [ ] Weigh the terms: price (one-off or recurring), the audit's conditions, whether a Google
      agreement is still needed, and whether their route covers fetching the CDM from Google's
      component update service. If it isn't affordable, desktop ships without DRM (design.md §12).
- [ ] Review any agreement. **Get legal advice before signing**: distribution terms, robustness
      obligations, termination, governing law, and anything about open source or forks.
- [ ] Sign. Store the agreement privately (never in this repository).
- [ ] Add `*.pem`, `*.key`, `*.csr` and `*vmp*` to `.gitignore`, then generate **dev and
      production key pairs plus CSRs** as castLabs asks, and send the CSRs. Keep the private keys in
      a secrets store or HSM (§6).
- [ ] Pass the audit; receive the certificates and the signing tooling and docs.
- [ ] Add VMP signing to the release pipeline: **macOS: VMP before codesign; Windows: VMP after
      Authenticode; Linux: none.**
- [ ] Run the streaming test matrix (design.md §7.12) with the dev certificate, then production.
- [ ] Update this file's status line.

---

## 4. Emails (you send these yourself)

### 4.1 Request to castLabs (sent)

**To:** 3pl@castlabs.com · **Subject:** Widevine VMP certification for a Chromium-based browser
(referred by Google)

> Google's Widevine team referred me to you for our Chromium-based browser. [Little Browser: what
> it is, platforms, public beta, notarised macOS builds, the CDM through the component updater.]
> Could you tell me:
> 1. Whether you certify and VMP-sign custom Chromium browser builds (not ECS/Electron), and what
>    the compliance audit covers.
> 2. Pricing: whether it's one-off or recurring, and whether it's charged per release, per platform
>    or per user. I'm an individual developer funding this myself, with no revenue from the
>    browser, so cost is a real constraint. Do you have pricing or terms that work for an
>    open-source project at this scale (fewer than 10,000 users expected in the first year)?
> 3. Whether I also need an agreement with Google on this route, and whether your route covers
>    fetching the CDM from Google's component update service.
> 4. How signing fits a release every ~4 weeks (macOS and Windows).
> 5. Typical timeline from first contact to production signing.

### 4.2 Follow-up (reply on the same thread)

> Hello, I'm following up on my request about VMP certification for Little Browser. Is there
> anything else you need from me, such as product, release or security details? I'm happy to
> provide it. Kind regards, Eugen Kozynin

---

## 5. Timeline expectations

| Step | Expected | Basis |
|---|---|---|
| castLabs' first reply | Not published | — |
| Audit, then signing | Their claim is "faster than ever" and "instant" signing after the audit | K1 |
| Planning assumption | **1–3 months from terms to signed production builds.** Desktop can ship without Widevine (design.md §12). | — |

---

## 6. Where the private material lives (not in git)

| Item | Where |
|---|---|
| Signed agreement, correspondence | Private document store (e.g. a password manager's secure notes or a private drive) |
| VMP private keys, passphrases | Secrets store / HSM used by the release pipeline; never on contributors' machines |
| VMP certificates | Release pipeline secrets |
| CDM binary | Never stored; fetched by users' browsers from Google |

Add `*.pem`, `*.key`, `*.csr` and `*vmp*` patterns to `.gitignore` before generating keys.

---

## 7. Open questions

| # | Question | Who answers |
|---|---|---|
| Q1 | castLabs' price, and whether it's affordable for an individual developer | castLabs, then you |
| Q2 | Does their route still need an agreement with Google, and will Google sign one with an individual? | castLabs |
| Q3 | Will Google's component update service serve the CDM to our build, and does anything need registering? (`desktop/patches/lb/update-checks.patch` lets only Widevine's check through.) | castLabs; testing |
| Q4 | Robustness obligations for a software (L3) desktop browser, and what the audit checks | castLabs |
| Q5 | Linux: VMP isn't needed, but do services still play on Linux for a non-Chrome browser? Test in the matrix. | Testing |

---

## 8. Sources (checked 2026-11-17)

**Official: Google / Widevine / Chromium**
- [W1] Widevine DRM overview: https://developers.google.com/widevine/drm/overview
- [W2] Widevine contact & support: https://developers.google.com/widevine/contact/support
- [W3] Widevine contact page: https://www.widevine.com/contact
- [W4] Widevine Licence Agreement (Mobile only, for the widevine@google.com reference): https://developers.google.com/widevine/contact/widevine-mobile-license-use
- [W5] Widevine 3PL programme: https://www.widevine.com/solutions/widevine-3pl
- [C1] Chromium `widevine.gni`: https://chromium.googlesource.com/chromium/src/+/main/third_party/widevine/cdm/widevine.gni
- [C2] Chromium `BUILD.gn`: https://chromium.googlesource.com/chromium/src/+/main/third_party/widevine/cdm/BUILD.gn
- [C3] Chromium `README.chromium`: https://chromium.googlesource.com/chromium/src/+/main/third_party/widevine/README.chromium

**Vendor: castLabs (Google 3PL partner)**
- [K1] castLabs Widevine certification: https://castlabs.com/security/widevine-certification/
- [K2] castLabs EVS (VMP signing) wiki: https://github.com/castlabs/electron-releases/wiki/EVS
- [K3] castLabs ECS FAQ: https://github.com/castlabs/electron-releases/wiki/FAQ

**Reports by other browser makers / press**
- [R1] S. Maddock, "I tried creating a web browser, and Google blocked me" (2019-04-02): https://blog.samuelmaddock.com/posts/google-widevine-blocked-my-browser/
- [R2] S. Maddock, "The End of Indie Web Browsers" (2020-01-08): https://blog.samuelmaddock.com/posts/the-end-of-indie-web-browsers/
- [R3] Metastream–Widevine email thread (Dec 2018 – Apr 2019): https://blog.samuelmaddock.com/widevine/gmail-thread.html
- [R4] The Register (2019-04-03): https://www.theregister.com/2019/04/03/googles_widevine_drm/
- [R5] Brave wiki, "Support widevine on Brave linux" (deprecated, 2020): https://github.com/brave/brave-browser/wiki/Support-widevine-on-Brave-linux
- [R6] Vivaldi Help, Widevine CDM: https://help.vivaldi.com/?p=21781
- [R7] Helium FAQ: https://helium.computer/
- [R8] PiunikaWeb, "Helium browser DRM support coming soon" (2026-10-26): https://piunikaweb.com/2026/10/26/helium-browser-drm-support-coming-soon/
