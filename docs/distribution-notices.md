# Distribution notice review

## Rechecking a release

Run `python3 scripts/check_notice_inputs.py [stream.aar] [universal.apk]` from
the checkout with Python 3.9+ and Cargo. This compares the version and license
expression of each external package with the index in `LICENSES/Rust.txt`.
It also checks all native libraries in any supplied Android archives. Inspect
changed source packages and their licenses before updating the index or hashes.
The inventory check cannot detect changes to embedded dependencies with
unchanged package versions or prove that a license grant covers a use.

Check the files inside each final package separately against the root LICENSE
and LICENSES directory. Shipped notices use LF line endings (`text eol=lf` in
`.gitattributes`), and `scripts/release/notices.py` compares packaged notices
byte-for-byte against the committed `HEAD` blobs whenever the checkout differs
only by CRLF conversion. On macOS, set `COPYFILE_DISABLE=1` when creating tar
archives to prevent extra AppleDouble files. Recheck bytes after signing.

## Evidence

- The two Cargo lockfiles at 096e122 and the proposed release at aee8dd6 differ
  only in first-party version numbers. The check covers normal dependencies
  (including procedural macros) on macOS arm64 and x64, Windows x64 and Linux
  x64 for CLI, with ios enabled on macOS. Desktop covers both Macs and Windows
  x64. The integrated candidate includes 463 external package versions.
  Independent scrcpy download staging in 05812d2 brings tempfile, rustix and
  linux-raw-sys into the normal trees. Their license and copyright files
  were read from crate archives verified against Cargo.lock checksums. It excludes dev-only
  and build-only dependency edges. Static linkage and dead-code elimination
  vary by build.
- Rust.txt groups identical license texts, retaining the upstream filenames
  and package versions. For packages missing root license files, the index
  links source revisions from the crate's .cargo_vcs_info.json where available.
  The two precis crates use their declared Apache option. Selectors uses MPL.
  The objc2 repository references MIT terms and documents SDK restrictions.
  Nested notices include ring, regex-syntax, rkyv_derive and tracing-core.
  The Windows MSVC loader from webview2-com-sys matches the static x64 library
  in the [Microsoft SDK](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47)
  with SHA-256 `89c6b872783b8f6c3cedbff618adb42082d455c615453ae10cfc753f1e8f25d8`.
- The local macOS arm64 release builds produced static OpenH264 common,
  encoder, decoder and processing archives. The build scripts selected static
  Homebrew Opus 1.6.1. Check the actual libopus version on every runner.
  A system library update can change required notices without a lockfile diff.
- The [1.3.10 AAR](https://repo.maven.apache.org/maven2/io/getstream/stream-webrtc-android/1.3.10/)
  SHA-256 was `afa3b0feaa2902f6ece10e67ce3b7e6d9def18a86b73f0c6a524209cb938aa96`.
  All four libraries matched the Git blobs in the
  [m125.4 update](https://github.com/GetStream/webrtc-android/commit/37b8867763b8b64f2050b3a5e959e1eef1b687d9)
  and [1.3.10 tree](https://github.com/GetStream/webrtc-android/tree/5d388e533d87f857e7de4a729630200cf9766369/stream-webrtc-android/libs).
  They matched the unsigned release APK built from Android 133558f with the
  58ee99c assets change. Paths in all four libraries reference Abseil,
  BoringSSL, libc++, libc++abi, Opus and protobuf.
- The AAR and classes.jar lack a consolidated native notice file. For each
  nonempty path in the [generator's two license maps](https://github.com/GetStream/webrtc/blob/m125.4/tools_webrtc/libs/generate_licenses.py),
  use the longest matching checkout prefix in
  [DEPS](https://github.com/GetStream/webrtc/blob/m125.4/DEPS), then read the
  file at that revision. Local paths come from m125.4. WebRTC.txt holds the
  main license. Android-WebRTC.txt groups matching texts and adds the IJG
  README and patent files for WebRTC, libaom, libvpx and libyuv.
- The local CLI tarball, desktop app tarball and unsigned universal APK passed
  the `scripts/release/notices.py` check from aee8dd6. Windows
  installers, Linux binaries, Intel Mac builds and signed artifacts still
  need their own release checks.

## Rights and decisions before distribution

1. **AVC/H.264.** The [pinned Cisco code](https://github.com/cisco/openh264/tree/1bca62311e447fd9c39fc93de2c4b96cd5ce971c)
   uses BSD-2-Clause. The [Cisco FAQ](https://www.openh264.org/faq.html)
   assigns applicable licensing fees for self-built distributions to the
   distributor. Verify coverage for the intended territories and products
   or hold affected desktop and ios-enabled CLI binaries. A change to Cisco's
   separately distributed module would require engineering and review of
   [its binary terms](https://www.openh264.org/BINARY_LICENSE.txt).
2. **Stream binaries.** The collected notices cover the upstream mapping.
   Exact linked targets require Stream's GN build graph or per-ABI notices.
   Obtain these from Stream or reproduce the build with the same patches and
   flags and run the upstream generator before claiming exhaustive coverage.
   Review Android codec rights separately from the Rust implementation.
3. **Design and media.** Commit 25b1754 added the React components. The local
   shimmer wraps a Button and the border uses CSS animation. Magic UI's
   [shimmer](https://github.com/magicuidesign/magicui/blob/1b6ac353c02eaff318a263b5a1a8dedd2f2c4b40/apps/www/registry/magicui/shimmer-button.tsx)
   and [border](https://github.com/magicuidesign/magicui/blob/1b6ac353c02eaff318a263b5a1a8dedd2f2c4b40/apps/www/registry/magicui/border-beam.tsx)
   use different implementations. Commit e6eb172 and the site's source cite
   21st.dev patterns including [beUI](https://21st.dev/@starc007/components/beui-download-button)
   and [fancy-ui](https://21st.dev/@rama/components/fancy-bento-grid).
   Multiple listings share the giant wordmark title. No pinned snippet or
   author record establishes which examples were used. Confirm any copied
   portions with the contributors and retain their precise notices or
   replace those portions. Keep the existing shadcn, Magic UI and icon credits.
   The vector identity and current screenshots trace to bbe7795 and the
   Android adaptive resources to 3300577. Verify original design files,
   screenshot permissions and third-party marks before making rights claims
   about those assets. Omit unconfirmed artwork from promotional materials.
4. **Platform terms.** Review the Xcode agreement for Apple SDK-derived
   bindings as flagged by the [objc2 maintainers](https://github.com/madsmtm/objc2/blob/d7d2fa23ceaa5e6096c923b081040e5d81b3b9df/LICENSE.md).
   Keep platform runtime and SDK terms separate from Skyphone's MIT grant.
