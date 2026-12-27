# Experimental macOS native entry

This is a developer trial for a dedicated InputMethodKit source. Normal builds exclude the sender. Nothing builds, installs, selects or launches the source as part of Dictation startup. There is no new preference or keyboard hook.

## Private test on a Mac

From the repository root, run `bash src-tauri/native-entry/test.sh` with Xcode command line tools and Homebrew Rust (or set `RUSTC`). It builds and plist-checks the production bundle, but only runs a separate fixture executable. It uses a new private directory under /private/tmp and removes it on exit.

The Rust harness imports the actual sender. A second process runs the production socket, validation and insertion code against an offscreen NSTextView with a two-unit selection. Only the client acquisition and focus provider are substituted. No registration, AX requests, system keystrokes, pasteboard, microphone or visible window are needed. The test checks exact UTF-8 output, including decomposed text, emoji, LF and a 64 KiB payload. It covers cancellation before and after preflight, stale focus and selection, secure and legacy clients, marked text, held and released modifiers, control characters, expiry, and an exception after an edit. Separate probes check both peer path pins and directory permissions.

On the trial Mac, 501 warm 252-byte samples took 369 µs median (564 µs p95) to connect and prepare the fixture and 153 µs median (215 µs p95) from commit through the reply. Setup includes creating the editor. Commit includes local IPC and the AppKit edit. These figures exclude real IMK proxy calls, accessibility, app launch, recording, transcription and display. They cannot establish a speedup over the existing paste path.

## Opt in for a future controlled session

Use an isolated development account with trusted executables. This requires separate manual setup. The scripts never change permissions in System Settings or register an input source.

1. Build Dictation on macOS with the Cargo feature `native-entry` (for example, `bun run tauri build --features native-entry --no-bundle` with normal build prerequisites). Record the canonical absolute path of the actual executable, including its filename.
2. Run `bash src-tauri/native-entry/build.sh "$PWD/NativeEntry.app" "/absolute/path/to/dictation"`. The output must be new. The second argument pins the only allowed sender. Create `~/.dictation-native` owned by the current user with mode 0700.
3. For a separately authorized live trial, the source bundle would need installation in the user's Library/Input Methods, availability in Keyboard settings, explicit user selection and existing Accessibility trust for the source process. It refuses without trust and never prompts. Local macOS signing and registration requirements remain untested. A selected source replaces the current IME. Do not use with a layout or IME you depend on until pass-through has been verified.
4. Choose Direct output, leave clipboard handling at Don't Modify and disable auto-submit. Launch a fresh Dictation process with `DICTATION_IMK_EXECUTABLE` set to the canonical absolute path of the selected bundle's Contents/MacOS/NativeEntry executable. A second launch cannot change the existing process environment. Use the normal dictation shortcut. To disable, restart without that variable and manually return to the preferred source.

With the variable present, an invalid configuration or unavailable target **suppresses automatic output**. Inspect the editor before manually recovering from history if saved. Even a successful reply only means the client call returned. Editors can cancel an edit silently.

## Delivery contract and limits

- One coordinator recording owns one connected Unix stream. Both sides check the private directory, peer UID and kernel-reported executable path before exchanging data. This is a local developer boundary. It trusts the account, directories and binaries. It cannot defend against same-user binary replacement, injection or PID reuse. Production needs signed peer identity verification tied to the connection.
- At recording start the source binds the active controller and client identifier to a unique frontmost app, focus generation, AX field and matching UTF-16 selection. AX and activation notifications are scoped to that request. The source observes changes without reading field contents. It requests no key events, overrides no layout and sends no synthetic input. Input-source changes, focus, value and selection notifications invalidate the request.
- After at most 120 seconds the ticket expires. Commit allows 300 ms including up to 100 ms for modifier release. The source rechecks before inviting the payload and again on its main thread before one current-selection insert. Dictation checks cancellation before sending text. Neither side retries. A late cancellation cannot revoke a dispatched edit. The source accepts 1–65536 UTF-8 bytes and rejects C0/C1 controls except LF.
- The guard intentionally rejects many editors, including clients missing required notifications or a reliable selection. Accessibility and IMK provide no atomic cross-process focus-and-edit transaction. Notification gaps, client proxy identity, secure input transitions, multiple selections, modifier timing, undo, shortcut pass-through, non-US layouts and editor-specific submit behavior need real verification. Test Notes, T3, Angl, rich and web editors with synthetic text before considering wider use. The start handshake is synchronous on the coordinator and can add latency. Socket reads and writes use 400 ms sender timeouts.
