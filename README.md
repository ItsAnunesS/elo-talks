<p align="center">
  <img src="docs/assets/banner.svg" width="100%" alt="Elo Talks - Separate accounts. One private space." />
</p>

<p align="center">
  <a href="https://github.com/ItsAnunesS/elo-talks/releases/latest"><img src="docs/assets/button-download.svg" width="146" height="42" alt="Download" /></a>
  <a href="docs/SECURITY.md"><img src="docs/assets/button-security.svg" width="146" height="42" alt="Security" /></a>
  <a href="docs/RELEASE-0.5.md"><img src="docs/assets/button-releases.svg" width="146" height="42" alt="Release notes" /></a>
  <a href="https://github.com/ItsAnunesS/elo-talks/issues"><img src="docs/assets/button-issues.svg" width="146" height="42" alt="Issues" /></a>
  <a href="CONTRIBUTING.md"><img src="docs/assets/button-contribute.svg" width="146" height="42" alt="Contribute" /></a>
</p>

<p align="center">
  <a href="https://github.com/ItsAnunesS/elo-talks/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/ItsAnunesS/elo-talks/release.yml?branch=release&amp;style=for-the-badge&amp;label=build&amp;labelColor=24252e&amp;logo=githubactions&amp;logoColor=b3a4ff" alt="Build status" /></a>
  <a href="https://github.com/ItsAnunesS/elo-talks/releases/latest"><img src="https://img.shields.io/github/v/release/ItsAnunesS/elo-talks?style=for-the-badge&amp;label=version&amp;labelColor=24252e&amp;color=b3a4ff" alt="Latest release" /></a>
</p>

# Elo Talks

A desktop app for managing multiple WhatsApp accounts on Linux, with a Windows x64
build path described below. Organize
personal and work accounts into workspaces, keep them connected in the background,
and protect their local profiles with an encrypted vault.

Local workspaces and channels can be reordered by dragging them onto an insertion
marker, or with Alt+Up/Down while focused. Drag a channel onto a category or
workspace to move it. The order is saved in the encrypted vault. Server-managed
structure remains read-only.

Attach files or images by dropping them into an open WhatsApp conversation.
You can also copy files in your file manager and press Ctrl+V in the message box;
text and copied images continue to use Chromium's native paste. File-manager
transfers accept up to 100 local files and 2 GB in total. Folders and Elo's private
vault files are excluded. WhatsApp prepares the attachments for your confirmation;
Elo does not send them automatically.

Built with **Tauri 3, Rust and Chromium Embedded Framework (CEF)**, without Electron.
The Tauri/CEF prereleases and Chromium distribution are pinned. Server controls are
hidden; local accounts and encrypted backups remain available.

## What it does

- **Workspaces and channels.** Group accounts into categories, pin favorites and
  filter channels with unread activity.
- **Separate sessions.** Each account has its own browser context and persistent
  profile. Switching channels keeps other accounts running.
- **Local protection.** Unlock with a master password, an optional device PIN or a
  compatible FIDO2 key. Account processes stop before the vault is unmounted.
- **Encrypted backups.** Export a closed vault with a separate password and
  restore workspaces and account profiles into a new Linux installation. See
  [backup instructions and limitations](docs/RELEASE-0.5.md).
- **Desktop notifications.** Choose private alerts, workspace/account names or message
  previews with optional sender photos. Pause notifications globally or mute individual accounts.
- **Verified updates.** A bundled launcher checks for updates before opening the
  app. During use, updates prepare in the background and wait for you to restart.
- **Keyboard-friendly navigation.** Search channels with `Ctrl+K`, adjust text size
  and density, and respect the system's reduced-motion setting.

## Get started

1. Download the **Linux x86_64 AppImage** from [Releases](https://github.com/ItsAnunesS/elo-talks/releases/latest).
2. [Verify its signature and checksum](docs/SECURITY.md#distribution), make the file
   executable, and open it.
3. Create a master password, add a WhatsApp channel, and link it by scanning the QR
   code from WhatsApp on your phone.

Keep your master password safe. There is no server-side recovery if you lose all
enrolled unlock methods.

**Platform status:** Fedora 44 and Ubuntu 24.04 are the target systems. Clean-system
validation is still pending; a published AppImage is not a compatibility or
security certification. See [validation status](docs/VALIDATION.md).

## Everyday use

Closing the window keeps accounts running when a supported tray is available.
Use **Quit** to exit. Screen lock, session inactivity and suspension request vault
closure; if closure fails, the app shows recovery instead of claiming it is locked.

Enable notifications in WhatsApp as well as Elo Talks. Unread badges use WhatsApp's
counter when available, with a notification-based fallback. They are not guaranteed
message totals. Notification previews may remain in your desktop's history.

The startup launcher requires successful verification and offers retry or quit if it fails. Background
check intervals are configurable in Settings. Gear Lever and compatible AppImage
managers can also discover updates through embedded zsync metadata; that does not
mean those managers verify Sigstore signatures.

## Security boundaries

Profiles are stored in a gocryptfs vault. Remote WhatsApp views receive no Tauri
capabilities, and each account uses an isolated Chromium context.

An unlocked vault cannot protect against a compromised operating system. Exported
attachments, desktop notification history and unprotected swap are outside its
protection.

Account views use Chromium WebRTC. Elo asks for microphone and camera access per
account and saves your choice inside the vault. Revoke access or ask again under
Settings → Security; changing access reloads that account and ends active calls. Calls
worked in the separate CEF prototype; acceptance in the complete packaged app is
tracked in [validation status](docs/VALIDATION.md).

When upgrading from WebKit, the vault, accounts and old profiles are preserved.
Link each account again by QR: Chromium uses new profiles inside the same vault.
WebKit session databases are not copied into Chromium.

Read the [security model](docs/SECURITY.md) for details and limitations. The
[0.5 release notes](docs/RELEASE-0.5.md) describe the current release series.

## Development

Development builds use `elo-talks-dev` below the XDG data and runtime directories;
installed production builds retain `elo-talks`. Development does not reuse the
installed vault, IPC socket or autostart entry. Existing development accounts that
were linked in the production vault are not automatically copied into this new
namespace. Browser cookies use the system secret store consistently, while all
account storage remains inside the encrypted vault.

Linux launchers and native windows use the `dev.anuness.elotalks` identity.
The AppImage includes PNG icons at 32, 128 and 512 pixels; its startup launcher
also uses the embedded logo without relying on the desktop's icon theme.
Existing AppImage-manager launchers retain their names and launch commands when
their icon and window association are refreshed.

The Windows build uses the same local shell and CEF policy with an ICO icon.
macOS remains unsupported. GNOME, KDE Plasma and Xfce desktop integration still
requires acceptance on each supported distribution.

## Windows x64

The Windows target uses the same Rust controller, catalog, encrypted-backup format,
local interface and optional Elo Talks server API. The server still synchronizes
structure and permissions only. WhatsApp sessions remain in the local encrypted
vault; changing computers still requires linking WhatsApp or explicitly restoring
an encrypted backup. No Pegasus backend or separate Windows service is involved.

- Both installers include the pinned official Dokany 2 filesystem driver offline.
  The EXE prepares it during setup; the per-user MSI prepares it automatically on
  first launch if it is missing. Driver installation can require administrator
  consent. No separate download is needed, and uninstalling Elo Talks retains this
  shared system driver. A requested Windows restart may still be necessary.
- EXE and MSI setup use Elo Talks artwork and the actual project license. The
  native startup window uses the app's dark appearance, embedded logo, Segoe UI
  fonts and DPI-scaled controls. Driver setup and update work run off the UI thread;
  failures offer retry or quit, and installation blocks voluntary shutdown.
- CEF runs through its matching official bootstrap executable and the application
  DLL. Both browser initialization and subprocess execution receive the bootstrap's
  sandbox broker. A missing broker is an error, never a request to disable sandboxing.
- A project-private cppcryptfs build mounts the same gocryptfs-compatible ciphertext.
  Its pipe, mutex and registry namespaces are isolated per vault. Keys enter through
  stdin and an authenticated helper pipe, never process arguments. Busy mounts must
  remain in recovery until open handles close; forced unmount is disabled.
- The bootstrap EXE, installer and Start menu shortcut use the Elo Talks icon.
  The installer registers the same app identity, display name and local icon for
  Windows notifications. Branding replaces only the bootstrap icon resources;
  executable code is compared before and after, and signed inputs are rejected.
- PIN protection uses current-user DPAPI. Master-password unlock remains available.
  Hardware-key unlock is not implemented on Windows; imported key envelopes remain
  preserved for Linux. Configure a new local PIN after restoring on another computer.
- The controller uses PID-bound private named pipes, owned process jobs, current-user
  file ACLs and WTS/power monitoring. Account profiles and browser temporary files stay
  inside the mounted vault. Unverifiable lock/session state prevents unlocking.
- Updates retain the existing required startup check and Sigstore/checksum validation.
  After confirmed account and vault closure, a copied updater waits for the old
  controller to exit before running the verified MSI and restarting the expected version.

The release workflow builds Linux and Windows from the same commit and version.
Publication waits for both build jobs, verifies the producer checksums, and signs
one manifest covering all artifacts. Windows outputs are `Elo.Talks_<version>_x64.msi`
and `Elo.Talks_<version>_x64-setup.exe`. Sigstore provenance does not replace Windows
Authenticode signing; no Windows signing certificate is configured in this repository.

Windows validation uses synthetic accounts and a fresh temporary profile on the
GitHub runner. It checks ciphertext/remount persistence, refusal to detach busy
mounts, backup restoration, native shell startup with a restricted CEF child token,
offline driver preparation, launcher responsiveness/recovery controls and MSI/EXE
install/uninstall. It does not open installed user sessions. Actual
WhatsApp linking, device permissions, desktop notification delivery, sleep/resume
and upgrading a real installation still need acceptance on the target Windows PC.

For a local Windows build, install the pinned Rust toolchain, Visual Studio 2022
with C++/MFC and Spectre-mitigated libraries, Perl/NASM, Python 3.15.2, Go 1.27.4 and
a .NET SDK. The scripts fetch checksum-pinned CEF, cppcryptfs, Dokany, OpenSSL and
RapidJSON inputs. WiX 7.0.1 is used for MSI/EXE authoring; its
[commercial-use conditions](https://docs.firegiant.com/wix/osmf/) apply where relevant.

```powershell
./scripts/build-windows-helpers.ps1
./scripts/build-windows.ps1
```

The `test-windows.ps1` acceptance script deliberately refuses to run outside a
disposable GitHub Actions runner. The Windows workflow can also be dispatched
manually on `release` to collect build diagnostics without publishing a release.

## Linux development

Use the pinned Rust toolchain and lockfiles. Native Linux builds require GTK4 >= 4.14,
`glib-compile-resources` from the GLib development tools, CEF, libfido2, D-Bus
and the packaging tools listed in the
[release workflow](.github/workflows/release.yml). The local interface uses HTML,
CSS and JavaScript with no runtime npm dependencies.

```sh
npm ci --ignore-scripts
export CEF_PATH="$(python3 scripts/prepare-cef.py)"
bash scripts/prepare-helper.sh
bash scripts/prepare-updater.sh
cargo test --locked
npm run format:check
npm run test:ui
python3 -m unittest discover -s tests -v
```

Browser tests require Playwright Chromium. Run `go test ./...` from `updater/`
for the updater suite. Native tests use isolated graphical sessions and synthetic
data; they do not replace testing on supported systems.

| Directory | Purpose |
| --- | --- |
| `src-tauri/src/` | Controller, launcher, vault and native integrations |
| `ui/` | Local interface and account navigation |
| `updater/` | Download, verification and AppImage replacement |
| `tests/` | Browser regressions and repository checks |
| `scripts/` | Build, packaging and release tooling |

See [Contributing](CONTRIBUTING.md), [agent guidelines](AGENTS.md) and
[release instructions](docs/RELEASING.md) before submitting changes.

### Docker and CEF

`Dockerfile.cef` builds the complete app against Ubuntu 24.04, matching CI.
`scripts/prepare-cef.py` verifies the pinned archive's size and SHA-256 before
extracting it. `scripts/build-appimage.sh` uses the existing checksum-pinned
packager, preserves zsync metadata and bundles CEF with the updater and gocryptfs.
The app never disables Chromium sandboxing or installs a host AppArmor exception.
Hosts must permit Chromium's unprivileged user namespaces.

The original `prototypes/tauri-cef` workspace remains a historical calling probe;
it is not the application or the release artifact. See
[the integration record](docs/WHATSAPP_INTEGRATION.md).
