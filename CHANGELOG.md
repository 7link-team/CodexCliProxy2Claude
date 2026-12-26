# Changelog

## 0.2.7

- Expose Codex models for client discovery and selection, including Claude Code model IDs with the `[1m]` suffix.
- Return a clear client error for prompts that exceed the Codex character limit and disable approval prompts in non-interactive requests.

## 0.2.6

- Remove cumulative usage totals from the desktop activity bar while retaining live activity rates.

## 0.2.5

- Calculate live activity rates using the actual sampling interval and preserve fractional request rates.
- Publish periodic metrics snapshots, display cumulative request and token usage, and clarify when Codex reports token usage.
- Add five-platform GitHub Actions regression coverage for published installers, portable updates, service recovery and configuration rollback.
- Restore Linux services after a failed configuration change exhausts systemd's restart limit.
- Include the missing X11 keyboard runtime dependency in Linux installation packages.

## 0.2.4

- Keep services running when saving unchanged settings; drain requests before applying changed proxy parameters and restore the previous configuration if startup fails.

## 0.2.3

- Use Mercury-inspired light/dark native styling and Manrope typography.
- Add login launch, silent tray startup and automatic service startup preferences.
- Increase the default window size and make the settings dialog scrollable.
- Check for updates every 30 minutes in a background worker; drain accepted requests before restarting the service and preserve hidden-window state.

## 0.2.2

- Publish per-user Windows setup EXE, macOS DMG and Linux DEB alongside portable CLI and desktop binaries.
- Select package-aware updates for installed Linux and macOS applications.

## 0.2.1

- Restore hidden or minimized windows directly from the Windows tray and unminimize on all platforms.

## 0.2.0

- Add GitHub Actions multi-platform builds, automatic version tags and releases.
- Add checksum-verified updates for CLI and desktop, with automatic desktop checks.

## 0.1.9

- Push activity changes through an authenticated SSE connection and refresh rate samples at 100 ms intervals while active traffic is recent.
- Remove the tray request counter toggle.

## 0.1.8

- Display the Windows tray request counter even while idle, simplify the tray menu, and show only current activity rates in the window and tooltip.

## 0.1.7

- Move live request statistics into a responsive bottom status bar.

## 0.1.6

- Replace the Windows floating status bar with a notification-area request count.
- Add a settings dialog, English and Chinese localization, and Light/Dark/Auto themes.

## 0.1.5

- Add a live statistics sidebar and persistent taskbar-adjacent status display.
- Unify window, executable and tray icon artwork.

## 0.1.4

- Show request activity, total requests, failed requests, tokens, latency and payload throughput in the tray.
- Add authenticated per-process metrics endpoint.

## 0.1.3

- Add a colored status indicator to the native tray menu.

## 0.1.2

- Display service state in the tray menu and enable Start or Stop according to the current state.

## 0.1.1

- Keep background service polling independent of UI actions and update the tray only when status changes.

## 0.1.0

- Rust CLI and embedded desktop proxy.
- Anthropic Messages API, client-side tool calls, SSE and key authentication.
- Cross-platform user service management and native system tray.
- Connection settings and persistent desktop configuration.
