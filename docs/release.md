# Skyphone full release

Use the same reviewed commit for the Android APK, six desktop files, four CLI archives and documentation. Published tags keep their original workflows. Run this procedure only for the integrated Android release and later versions.

## Acceptance before tagging

- Confirm the version in both Cargo manifests and locks, npm manifest and lock, and Tauri config. Run `python3 -B -m unittest discover -s scripts/release`. The release Gradle init script derives Android versionName from npm and versionCode as major × 10000 + minor × 100 + patch (0.3.0 → 300). Use minor and patch below 100. A normal development build keeps its own defaults.
- Review all localized README links, screenshots, platform requirements and both languages in `scripts/release/notes.md`. Check the primary link is the computer one-sentence setup, followed by the standalone Android APK. Confirm Android permission and account instructions against the final build.
- On both Android and desktop, verify that Fastest is restricted to ChatGPT Pro Max and that the usage warning (up to about 10× the default) appears before selection. Confirm both languages in the release notes match the tested behavior.
- Check the approved license declaration against the final LICENSE and required notices in desktop, Android, CLI archives and release notes before tagging.
- Run full CI and a build-only Release workflow on the candidate. Verify desktop preview before login, particle onboarding, sign-in and end-to-end control on OPPO. Test all target installers and CLI archives.
- From a fresh clean checkout of that commit on the signing Mac with JDK 21 and Android SDK 36, set `JAVA_HOME` and `ANDROID_HOME`. Run `scripts/release/android.sh sign` once. It runs both Android unit test variants, builds release, signs locally, verifies the embedded Git commit, certificate, package, version, minimum SDK and flags, then prints SHA-256. Keep that exact APK and digest. Use `scripts/release/android.sh verify` to recheck.
- On a real phone test sideload, coexistence with the debug app, sign-in, voice at startup without overlay permission, accessibility, screen sharing, control, stop, restart and network recovery with the computer disconnected. Check permission denial and recovery. Rebuild and repeat acceptance if the commit changes.

## Distribution notices

Integrate the approved root MIT LICENSE, complete LICENSES tree, Android asset task and Tauri resource mapping before packaging. Keep required third-party NOTICE files under LICENSES. A new required top-level notice or changed resource layout needs a corresponding packager and checker update. Confirm completeness with the license reviewer separately from comparing the shipped bytes.

Run `python3 -B scripts/release/notices.py "relative/path/to/package"` at repository root. Each argument may be a relative glob matching exactly one file. `LICENSE` and `LICENSES/**` are pinned to `text eol=lf` in `.gitattributes`; Windows builders also run `python -B scripts/release/notices.py --restore` after checkout to write the tracked notices directly from `HEAD` blobs before packaging. When the checkout differs from `HEAD` only by CRLF conversion, `notices.py` compares packages against the canonical `HEAD` blob bytes on every OS. The workflow checks CLI archive roots, APK assets and both macOS bundles under skyphone.app/Contents/Resources. For Windows it uses an administrative MSI extraction and 7-Zip extraction of the NSIS installer on the Windows builder, then checks the installed resource layout. Verify both installed applications on clean Windows test machines before release. Missing, changed or duplicate notices must block publication.

## Android login release gates

The current adapter follows `android/app-links/README.md`. The candidate domain is not proof of approval. Keep `scripts/release/android-login.sha256` at `UNAPPROVED` until the service approves a production Android public client and exact App Link. A provider or callback change requires review of `android_login.py`, its tests and the pin.

Two explicit release modes are supported:

- **`UNAPPROVED` (login-disabled, used by v0.3.0):** No registration variables may be set. Builds compile an empty client ID/redirect and disable the `ChatGptCallback` alias; `android_login.py` verifies the disabled alias, empty registration literals and the "login not yet open" notice in the APK. Publication requires `login_disabled=true` (`ANDROID_LOGIN_DISABLED=true`) and forbids claiming `domain_verified`, `user_authorized` or `session_verified`.
- **Approved (login-enabled):** Both public registration values below must match the committed pin. `android_login.py` verifies the enabled autoVerify App Link and OIDC implementation, and publication additionally requires all three live acceptance gates below.

The build-only workflow without a draft ID, `scripts/release/android.sh build` and ordinary debug builds remain usable without registration.

Set only these public values in the signing shell and matching GitHub Actions **variables**. Never supply a client secret, credential, token, callback query, cookie or account data. Both registration values are visible in the APK.

| Environment and repository variable | Gradle project property |
| --- | --- |
| `ANDROID_PUBLIC_CLIENT_ID` | `skyphoneChatGptClientId` |
| `ANDROID_PUBLIC_REDIRECT` | `skyphoneChatGptRedirect` |

For this adapter the registered URL must be exactly `https://skyphone.dev/oauth/android/callback`. Run `python3 -B scripts/release/android_login.py fingerprint` to print only the digest. Independently compare the approved registration, review the digest and commit it to the pin file before building the candidate. The digest binds the two ASCII values in table order separated by one LF. The production build passes them through Gradle's environment mapping. Run `python3 -B scripts/release/android_login.py build` to inspect the unsigned APK without signing. Signing checks both unsigned and signed output. Publication checks the downloaded signed draft again. SDK command-line tools latest must include apkanalyzer.

Static checks inspect the enabled callback, exact intent filter, compiled public registration, launcher and OIDC implementation. They cannot demonstrate service approval or successful login. Keep separate evidence for the exact accepted APK digest. Each workflow confirmation defaults to false. Never confirm a simulated result.

1. `domain_verified` requires the production HTTPS callback and assetlinks.json to work directly, the production package and certificate to match, and Android to report the domain verified and link handling enabled.
2. `user_authorized` requires a clean installation, real user consent in the system browser, return to the application and verified identity. Check denial and sign-out as well.
3. `session_verified` requires separately approved realtime access and a live Skydive session including an actual action and stop on the same installation, without imported credentials, an earlier private session or a computer. Identity-only login cannot satisfy this gate.

## Signing Mac

The current identity already exists. Never run `create` again for Skyphone. The public pin in `scripts/release/android-cert.sha256` is independent of the APK digest. Keep the encrypted PKCS12, login Keychain and helper outside the repository. Do not upload them to GitHub.

The private parent is `~/Library/Application Support/Skyphone`. Its `Signing/signer` executable uses the login Keychain item with service `dev.skyphone.android.release` and account `skyphone-release`. It passes the generated password to fixed local tools through a pipe. The helper expects Homebrew OpenJDK 21 and Android SDK build-tools 36.0.0. Run `signer certificate` to inspect public metadata.

For a new identity only, first check for existing stores and Keychain items. With umask 077 create a new private parent and its Signing and Backup directories, compile `scripts/release/Signer.swift` with `xcrun swiftc` to Signing/signer and invoke its `create` command once. Creation refuses an existing key or matching Keychain entry. If interrupted, preserve both and investigate before retrying.

The encrypted backup at `Backup/release.p12` is on the same machine. The owner should secure an off-device copy and an independent protected Keychain recovery path. To test recovery, use `signer restore-test input.apk output.apk` with a fresh output path, then `SIGNED_APK=output.apk scripts/release/android.sh verify` from the same checkout. If the primary is missing, restore the authenticated backup to `Signing/release.p12` with mode 0600 in a 0700 directory and restore login Keychain access. Never overwrite a surviving store. Losing both the password and its recovery path prevents future updates under this identity.

## One publication after approval

1. Recheck the accepted SHA and that no tag or release already occupies the intended version. Create the approved tag once. A tag push builds and tests only. Never move the tag to retry.
2. Create one stable draft using the existing tag with `gh release create "$tag" "$apk" --draft --verify-tag --title "Skyphone $tag" --notes "Pending verification"`. Supply only the accepted signed APK. Obtain the numeric draft ID from the repository releases API with write access. Check the tag, draft status and uploaded APK.
3. Dispatch Release at the existing tag, supplying `draft_id` and `apk_sha256` from the local signing output. Confirm all three Android gates above for this digest. This is the publication action. Blank draft ID means builds only. The workflow runs CI, rebuilds unsigned Android and all desktop and CLI targets, verifies the draft APK, checks the exact inventory and uploads the ten remaining packages and SHA256SUMS.txt. It compares every server digest and the tag commit before publishing the draft in one update.
4. If interrupted, inspect draft state before retrying. A partial draft remains private. After review, remove only incomplete run uploads to restore the original APK-only draft. Reuse the same draft and tag. If the final API response was lost, check public state first.
5. Verify all twelve direct downloads and run `shasum -a 256 -c SHA256SUMS.txt`. Check the release notes and README links on GitHub. The notes control download ordering. GitHub controls the separate Assets list.
