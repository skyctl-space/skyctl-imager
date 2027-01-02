# Signing and notarizing the macOS builds

Status: **built, not yet run with a real Apple account.** Until the secrets below exist, nothing changes: the window's `.app` is signed ad hoc and the command line's macOS binaries are unsigned, as before, with a warning in the log (`Apple signing secrets are not set: signing was skipped`). With all of them set, the macOS command line binaries in a release (Apple silicon only: there is no Intel Mac build) are signed with the Developer ID Application certificate (hardened runtime, secure timestamp) and notarized, and a manual run of the *Window* workflow signs, notarizes and staples `SkyCtl Imager.app`. Notarization itself could not be tried without the account; the rest was tried with a throwaway self-signed certificate (see [Tested and not tested](#tested-and-not-tested)).

The same scaffolding, with the same secret names, is in `skyctl-space/skyctl` and `skyctl-space/sunlapse` (their own `docs/releasing-macos-signing.md`). One Apple Developer account serves all three, and later iOS.

## What the owner does

One time, on the Mac, as the account holder.

1. **Join the Apple Developer Program** (developer.apple.com/programs, individual, paid yearly). Wait for the confirmation mail.
2. **Make the certificate.** Open *Keychain Access > Certificate Assistant > Request a Certificate From a Certificate Authority*. Your email, a common name (for example `SkyCtl signing`), *Saved to disk*, then Continue. This also makes the private key in your keychain.
3. At developer.apple.com/account > *Certificates, IDs & Profiles* > Certificates > **+**, choose **Developer ID Application** (not "Developer ID Installer", not "Apple Development"), upload the `.certSigningRequest`, download the `.cer`, double-click it to add it to the keychain. (Only the account holder can create a Developer ID certificate.)
4. **Export it as .p12.** In Keychain Access, *My Certificates*, expand "Developer ID Application: Your Name (TEAMID)" so the private key shows under it, select the certificate row, *File > Export Items*, format *Personal Information Exchange (.p12)*, set a strong password. Keep the file out of the repository.
5. **Make the App Store Connect API key.** appstoreconnect.apple.com > *Users and Access > Integrations > App Store Connect API > Team Keys > +*. Name `SkyCtl notary`, access **Developer** (or *App Manager*). Download the `AuthKey_XXXXXXXXXX.p8` (it can be downloaded once only). Note the **Key ID** (ten characters) and, at the top of the page, the **Issuer ID** (a UUID).
6. **Find the identity name and the team id:** `security find-identity -v -p codesigning` shows `"Developer ID Application: Your Name (ABCDE12345)"`; `ABCDE12345` is the team id.
7. **Set the secrets** in all three repositories (the names are the same in all of them):

```sh
for R in skyctl-space/skyctl skyctl-space/skyctl-imager skyctl-space/sunlapse; do
  base64 -i cert.p12 | gh secret set APPLE_CERTIFICATE -R "$R"
  gh secret set APPLE_CERTIFICATE_PASSWORD -R "$R"          # paste the .p12 password
  gh secret set APPLE_SIGNING_IDENTITY -R "$R" --body 'Developer ID Application: Your Name (ABCDE12345)'
  gh secret set APPLE_TEAM_ID -R "$R" --body 'ABCDE12345'
  gh secret set APPLE_API_KEY_ID -R "$R" --body 'XXXXXXXXXX'
  gh secret set APPLE_API_ISSUER -R "$R" --body 'xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx'
  gh secret set APPLE_API_KEY_P8 -R "$R" < AuthKey_XXXXXXXXXX.p8
done
```

8. **Try it before a release:** Actions > *Window* > Run workflow (branch `main`): the macOS job signs and notarizes the `.app` (a few minutes to a quarter of an hour at Apple), staples it, checks it with `spctl` (`source=Notarized Developer ID`) and uploads `skyctl-imager-window-macos-notarized`. And Actions > *Release* > Run workflow is the dry run of the command line's signing. If Apple says no, the log prints Apple's own report file by file.
9. Delete `cert.p12` and the `.p8` from the disk when done (the `.p8` can not be downloaded again; keep it in a password manager if you want it). A secret can be rotated by setting it again.
10. Done after the first notarized release: the guides say that macOS needs no "right-click, Open" (a bare command line needs the internet once on its first run).

Rules: all of the five required secrets (`APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER`, `APPLE_API_KEY_P8`) or none; some without the others fails the run naming the missing ones, so a half-set account never ships an unsigned release by accident. `APPLE_SIGNING_IDENTITY` is optional (the first Developer ID Application identity in the certificate is used), `APPLE_TEAM_ID` is optional (if set, the identity must be of that team). The secrets are read by one composite action (`.github/actions/apple-signing`, which calls `scripts/macos-ci-signing.sh setup`) that `window.yml` and `release.yml` both use, which keeps them in a temporary keychain and a key file in the runner's temp folder and removes both at the end (`if: always()`); later steps get them as `SKYCTL_*` variables, never as `APPLE_*`, because Tauri would act on `APPLE_CERTIFICATE` and `APPLE_API_*` itself and sign and notarize a second time. Signing is refused on a self-hosted runner (it would change that Mac's keychains).

## What is signed, and how

- `scripts/macos-sign.sh sign <app> <identity>` finds **every Mach-O in the app by its magic number**, signs them deepest first (`--options runtime --timestamp`), then the app. No `--deep`. In `SkyCtl Imager.app` these are `Contents/MacOS/skyctl-imager-window` (the window, the app's executable) and `Contents/MacOS/skyctl-imager` (the command line it runs). `verify --signed` then checks each alone and the bundle (`codesign --verify --deep --strict`). Without an identity the same code runs with `-`: ad hoc, the seal Apple silicon needs to run it.
- `scripts/macos-notarize.sh` zips the app with `ditto`, `xcrun notarytool submit --wait` with the API key, prints Apple's log when the answer is not *Accepted*, then `stapler staple` and `validate`. Used by `scripts/build-window-macos.sh` when `SKYCTL_SIGN_IDENTITY` and `SKYCTL_NOTARY_*` are set (the workflow sets them; never `APPLE_*`, which Tauri would act on itself).
- `release.yml`: each macOS build job signs `skyctl-imager` (`sign-file`) and notarizes it before `Package`. A bare program **cannot be stapled** (only apps, disk images and packages can): Gatekeeper asks Apple's servers the first time it runs, so a download needs the internet once. Linux and Windows steps are untouched.
- `release.yml`, job `window-macos`: the window app is built with the Developer ID and notarized by `scripts/build-window-macos.sh`, put in a disk image by `scripts/macos-make-dmg.sh` (signed, notarized and stapled), and `scripts/macos-check-notarized.sh --dmg` (the same check `window.yml` makes with `--app`) must see `source=Notarized Developer ID` and a stapled ticket on the image and on the app inside it, or the release fails. A tagged release without the Apple secrets fails too: it never ships an unsigned Mac app. (Until 0.1.0-beta.5 this job built the app ad hoc, so the beta.5 `.dmg` is NOT notarized.)
- The temporary keychain and the key file are made by `scripts/macos-ci-signing.sh setup` and deleted by `cleanup` (`if: always()`).

## Entitlements

`window/src-tauri/entitlements.plist` is **empty**, for both programs. No `get-task-allow` (notarization refuses it, `verify` fails on it); no `disable-library-validation` (nothing is loaded from outside the app: the programs are Rust, with no plug-ins and no vendor libraries); no JIT; no Apple Events; no USB or Bluetooth entitlement (those belong to the App Sandbox, the app is not sandboxed).

## The administrator prompt under the hardened runtime

`--elevate` (`crates/imager-cli/src/elevate.rs`) does not install a helper and does not use `authopen` or a privileged helper tool. The command line writes a small shell script in a private folder (0700) and asks macOS to run it as `do shell script "/bin/sh <script>" with administrator privileges` through `/usr/bin/osascript` (Apple's program, which shows Apple's authorization dialog; our code never sees the password). The script runs **our own signed binary again** as root (`current_exe`, inside the app), which relays its output through a file. Consequences:

- **Hardened runtime does not restrict this.** It limits things like JIT, code injection, debugging and unsigned libraries; it does not touch opening `/dev/rdiskN` as root, nor `osascript`, nor `sh`. The re-run binary is the same signed file, so its signature stays valid (the relaunch must not copy the binary somewhere else: it does not).
- **No Apple Events entitlement is needed**: `osascript` here controls no other application; `do shell script` is not an Apple event sent to an app that asks for Automation permission.
- **Notarization changes nothing about the privacy questions (TCC)**: Removable Volumes and Full Disk Access still apply to the elevated copy by themselves, root does not get around them (`preflight.rs` already reads every input first as the person). A notarized app that is given those permissions once keeps them across updates only while its Team ID and bundle id stay the same, which a Developer ID makes true (an ad hoc signature is a new identity at every build).
- USB access (`nusb`, the Rockchip loader and the CM4 boot ROM) is IOKit, not restricted by the hardened runtime without the sandbox. **Not tried on a real notarized build**: the first real flash from the signed app is the check.

## What could still fail on the first real notarization

- A bare binary is not an app: the zip submitted must hold a Mach-O signed with the runtime and a timestamp (it is, `sign-file` demands both); Apple's log would name it otherwise.
- The window's `.app` is assembled by the script, not by Tauri's bundler: the `Info.plist` is ours (identifier `app.skyctl.imager`, `LSMinimumSystemVersion` 12.0). A missing key in it would show in the log.
- `timestamp.apple.com` not answering (four tries are made), notarization taking long (`--timeout 90m`), a secret pasted wrong (a `.p12` without its private key, a changed `.p8`), the keychain partition list on a changed runner image ("User interaction is not allowed" from `codesign`).
- The first macOS run of the signed binary: sign, then `--version`; a failure there would be the signature.

## Tested and not tested

Tested here (macOS, no Apple account): `scripts/test-macos-sign.sh` (a fake app and a bare program, ad hoc, then a throwaway self-signed certificate with the hardened runtime and a real Apple timestamp), the window's build on the macOS runner unsigned, the release workflow's dry run unsigned. **Not tested, because it needs the account:** the certificate import with a real `.p12`, notarization, stapling, `spctl` saying "Notarized Developer ID", the elevation and the USB access under the hardened runtime.

## iOS

The same Apple Developer account serves iOS later; the Developer ID certificate above is for Mac apps outside the App Store only (iOS needs "Apple Distribution" and a provisioning profile).
