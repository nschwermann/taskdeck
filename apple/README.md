# Taskdeck for Apple platforms

```
apple/
  TaskdeckKit/        Swift package: generated client, sync, local store, app state (+ tests)
  Taskdeck/Shared/    SwiftUI views used by both apps, dictation, the Siri "Add Task" intent
  Taskdeck/Intents/   Code shared with the widget extension: the "Dictate a Task" intent
  Taskdeck/macOS/     The Mac app: window, commands, menu bar extra, dictation hotkey and panel
  Taskdeck/iOS/       The iOS app
  Taskdeck/Widgets/   iOS widget extension: the dictation widget and Control Center control
  Taskdeck/Resources/ Asset catalog (icon rendered by Scripts/make-icon.swift)
  project.yml         XcodeGen spec; the .xcodeproj is generated, not checked in
  Config/             Base.xcconfig, plus your gitignored Local.xcconfig
```

## Building

Needs Xcode 16 or later and `brew install xcodegen`.

```sh
cp Config/Local.example.xcconfig Config/Local.xcconfig   # team id and bundle id prefix
make project        # generate Taskdeck.xcodeproj, then open it in Xcode if you like
make test           # TaskdeckKit's tests
make install-mac    # Release build into /Applications
make install-ios DEVICE="My iPhone"
```

- The build runs the OpenAPI generator plugin. Xcode asks you to trust it the first time; the Makefile passes `-skipPackagePluginValidation`.
- Installing on an iPhone needs a team and Developer Mode on the phone (Settings → Privacy & Security). With a free Apple ID (a personal team) the iOS app stops launching after 7 days until you run `make install-ios` again; a paid developer account lasts a year.
- To find a personal team's id, pick the team once under Signing & Capabilities in Xcode, then read `OU=` from `security find-certificate -c "Apple Development" -p | openssl x509 -noout -subject`.
- The Mac app needs no provisioning profile, so a personal team's signature doesn't expire after 7 days there. A stable team signature also keeps the Keychain from asking again after each rebuild.
- Without a team, `make install-mac` signs the Mac app to run locally.

## Signing in

Create a device token on the server for each device, and paste it into the sign-in screen with the server's address:

```sh
taskdeck-server token create mac --kind device
```

The token goes to the Keychain, never to a file. Settings shows the sync state, connects Google Calendar, and signs out, which also erases the device's local copy.

## Testing against a real server

`APIRemoteTests` drives the generated client against a running server, and is skipped unless you point it at one. Use a throwaway database:

```sh
taskdeck-server --db /tmp/td.db token create test          # prints a token
TASKDECK_ADDR=127.0.0.1:8787 taskdeck-server --db /tmp/td.db serve &
TASKDECK_TEST_URL=http://127.0.0.1:8787 TASKDECK_TEST_TOKEN=<token> swift test --package-path TaskdeckKit
```
