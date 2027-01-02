# Bubsie with Rune

The iOS, Android and WebAssembly builds use one Rust app. The UI, input
handlers, accessibility labels and navigation live in `src/ui` and `src/app`.
Rune paints the browser canvas and publishes a corresponding DOM tree.
`web/platform.js` supplies browser services including Fetch, storage, history
and WebAuthn. The app shares its theme colors, icon paths, fonts and
[privacy policy](../web/src/lib/privacy.json) with the public pages in
`apps/web`. Build from the full checkout so Cargo can include those files.

See [Launching on the App Store and Google Play](STORE-LAUNCH.md) for
signing, reviewer access, store listings and release checks.

Change a screen once in [src/ui](src/ui). For instance, the
[entry editor](src/ui/entry.rs) uses the [shared sheet](src/ui/sheet.rs)
over the current log on all three targets. The sheet keeps the underlying
scroll position, limits focus to its controls and keeps the actions above
the keyboard. Use [src/platform](src/platform) and the native hosts for
OS integrations. Send their actions through [src/app](src/app) so they
follow the same validation, offline saving and sync rules as the screens.

### Settings

The gear opens a short hub. Each row shows the current value and opens a
page in the same sheet. Back goes up one page and Close leaves Settings.
Pages live in [src/ui/settings](src/ui/settings), one file each, and are
listed in the `Setting` enum.

[settings/os](src/ui/settings/os) holds what only one OS has. Each OS has
its own file, which can add three things:

- `rows` in the hub, under **This device**
- `sections` at the end of any shared page
- pages of its own, each a `Setting` variant opened from a row

These files check `State::os` when they run, so every build compiles them and
the tests cover each OS on one machine. Reach native features through
[src/platform.rs](src/platform.rs). Preview another OS with the
`settings-android`, `settings-ios`, `timer-notifications` and
`live-activities` [scenes](#checking-the-entry-editor).

See [Caregiver queries](ASSISTANT.md) for spoken answers, handovers and undo.

### Reminders and night mode

On iOS and Android, select a child and open **Settings → Reminders**. Each
reminder starts off. Choose an interval from 15 minutes to 24 hours in
15-minute steps. The initial value is two hours. Feeding and pumping count
from the start of the latest session, diapers from the last change and
sleep from the last wake-up. A running or paused timer puts its reminder
on hold. A reminder needs a matching log and a deadline still in the future.

This phone schedules one local notification per child and activity. A new
log, edit, deletion or undo updates the schedule, including offline changes.
Another caregiver’s changes take effect when this phone syncs. Switching
children keeps their reminders active. Removing a child clears that child’s
settings. Signing out clears pending reminders. Notification delivery depends
on system permissions, Focus and battery settings, and can be delayed.

Tap the moon beside the child’s name or use **Settings → Preferences → Night
mode** to dim the app, mute logging sounds and silence reminder alerts.
In [Bubsie Voice](android/VOICE.md), the microphone takes the moon’s place.
Use **Settings → This device → Night mode** there. This also mutes spoken
replies. Logging still gives a tactile confirmation where supported.
Night mode leaves the device brightness alone. Turning it off restores
the previous appearance and sound settings.

Run the commands below from the repository root. Use a current stable Rust
toolchain (1.99 or newer) with rustup. Cargo pins Rune and its dependencies in
`Cargo.lock`. The first build fetches the pinned Git revision.

## Browser

Follow the [development setup](../../README.md#development) to run the API,
web server, PostgreSQL and Mailpit. Install the matching wasm-bindgen CLI
and generate the web assets.

```sh
rustup target add wasm32-unknown-unknown
sh apps/rune/scripts/install-wasm-bindgen.sh
pnpm rune:web
```

Open [localhost:3000/dashboard](http://localhost:3000/dashboard). If the
servers are stopped, `pnpm dev` builds the app and starts them. Rebuild with
`pnpm rune:web` after Rust, browser bridge or embedded asset changes. Reload
once the browser has activated the updated worker.

The production `pnpm build` and web Docker image include the app. The Docker
build installs its own toolchain. Serve every path from the web service,
Wasm as `application/wasm`, and enable compression at the proxy. HTTPS or
localhost is needed for service workers, passkeys and cross-tab Web Locks.

The addresses in [app-routes.json](../web/src/lib/app-routes.json) all return
the same page. The app reads its own address, and the worker at `/sw.js`
answers them offline. Add a new address there and in
[links.rs](src/app/links.rs).

When a station switches to another Bubsie installation, the browser opens
that installation and asks to continue pairing. Allow anonymous `POST`
requests to `/rune/confirm-device` on the original web service. Preserve
the browser's `Origin` header. The web service confirms the pending code
only for the server chosen by the caregiver. Both installations need Rune
for this browser handoff.

Use `/history/week?week=2026-03-08` to open a week, or
`/history/list?date=2026-03-10` to open a day. The browser keeps one history
entry per open sheet. Sign-in and invitation parameters are removed from the
address bar on receipt.

### Updating from the earlier web app

Rune replaced a React app at the same addresses after version 0.6.0. On its
first open, [previous_web.rs](src/previous_web.rs) exchanges that app's refresh
token for a new session, copies its settings and queues its unsent entries.
The old records are removed once the new ones are saved. Refresh tokens last
30 days, so this code can go once installations have been updated for longer.

## Selecting a self-hosted server

On the sign-in screen, select **Advanced**, enter the web address of your
installation in **Server URL** and choose **Save server**. Include the
scheme and port, for example `https://family.example.com`. The app remembers
the address before you sign in, even when the server is offline. Open
**Advanced** again to change it or select **Use default**.

On iOS and Android, the saved address applies to email, passkeys and station
setup. The default is `https://bubsie.app`. To change the build default,
set `BUBSIE_MOBILE_WEB_URL` to the origin of your web app. The device
discovers the GraphQL URL from `/.well-known/config` when it connects.
Both services must be reachable from the device.

The phone apps only connect over HTTPS, so your family's log is encrypted on
your home network too. The one exception is a server on the device itself, such
as `http://localhost:3000`, for development.

### Home servers without a public certificate

You can use a certificate you made yourself. The first time the app meets it,
**Trust this server?** shows its SHA-256 fingerprint. Compare that with the one
on your server, then choose **Trust this certificate**.

```sh
openssl x509 -noout -fingerprint -sha256 -in server.crt
```

The app remembers the certificate for that address and port. If the web app and
the API have different addresses, it asks once for each. If the certificate
changes, the app sends nothing and asks again. A certificate from a public
authority never needs this, and `bubsie.app` never offers it. Passkeys and links
that open the app need a public certificate, so sign in with the emailed code.
Browsers show their own certificate warning.

In a browser, select **Open server** to sign in on the chosen site. The
original site remembers this choice. Returning to it lets you open the saved
address or change it if it is unavailable.
Accounts, passkeys and offline data stay with their own site.

For an Android emulator and a local stack using the documented default
ports, reverse both ports and select `http://localhost:3000` in Bubsie.

```sh
adb reverse tcp:3000 tcp:3000
adb reverse tcp:4000 tcp:4000
```

## Signing in by email

Choose **Continue with email**. Tap the link on the phone or type the
six-digit code where you requested it. Either works once within 15 minutes.
For local development, read the code in Mailpit. Older servers still send
only a link. **Use a link** accepts pasted links and invitations from the
selected origin, including its port.

Native requests use `/auth/verify#token=…`. If the browser opens this link,
it leaves the request intact unless you explicitly sign in there. Browser
requests use `/auth/verify/web#token=…`, outside the native link filters.
The fragment stays out of the HTTP request. Disable click tracking and
link rewriting for sign-in emails. Legacy URLs with query parameters and
invitations continue to work.

If the phone closes Bubsie while you read the email, the app can reopen
the code screen from a short-lived record in the system credential store.
It contains only the request ID, address, server and request time. The
server limits incorrect guesses to five per request. You can still use
the link after that. Resends wait 30 seconds and use a new request ID.

Invitations, station QR codes and shared weeks use `/dashboard/join`,
`/auth/approve` and `/history/week` on every platform.

## Privacy and deletion

The policy is available offline on the sign-in screen and in Settings.
The web page and the Rune apps use the same text. Rebuild the browser
bundle and both mobile apps when changing it. A self-hosted server
operator controls its own email, storage, backups and retention.

Deploy the API migration, API and web app before distributing a build.
Verify that `/privacy` and `/account/delete` open over HTTPS while signed
out. Account deletion requires an email code and explicit confirmation.
The API stores a keyed digest, expires it after 15 minutes, allows five
attempts and limits new codes to one per minute. Entering a new code
requires a fresh confirmation. Signing in after deletion creates a new
account.

Deletion revokes the account’s access on every device. The current app
also clears its saved journal, sign-in and unsent changes for that
caregiver. Other devices may still have offline copies. A shared family
keeps its baby profiles and other caregivers’ records with a new invite
code. The last caregiver’s deletion removes the family and its records.

## Downloading test builds

When you run the **CI** workflow manually in GitHub Actions, the Android
and iOS jobs keep their build artifacts for seven days. **Bubsie-Android**
includes an ARM64 debug APK and an unsigned release App Bundle.
**Bubsie-iOS** includes an ARM64 simulator app and an unsigned device IPA.
Extract `Bubsie-Simulator.zip` and drag `Bubsie.app` onto an open iOS
Simulator. An iPhone requires a signed build as described below.

## Android

Allow notifications to control running sleep, feed and pump timers. Expand a
timer to pause, resume, finish or switch sides where applicable. Each side
change or pause ends the current interval. Resuming starts a new interval,
so breaks do not count toward totals.

In Quick Settings, tap Edit and drag Sleep, Start feed and Wet diaper into
the active tiles. Check the selected baby's name before tapping. Sleep
toggles a timer, Start feed begins breastfeeding and Wet diaper logs one
wet diaper. Unlock before using tiles. When several babies or timers could
make a redacted notification ambiguous, unlock to choose the right one.

**Settings → Timer notifications** chooses which timers appear and whether
the lock screen shows the baby's name, side and elapsed time. Details are
hidden when locked unless you turn them on. Hiding a timer leaves it running.
If Android is blocking notifications, the page says so and links to the fix.

Care timers stay visible silently until someone finishes them. **Show in status bar** is on by default. Turn it off
to keep timers in the notification area only. Android controls the final
placement and lets you change the importance of each channel.

On Android 16 and later, Bubsie requests a
[Live Update](https://developer.android.com/develop/ui/views/notifications/live-update)
for a running timer you start here. The chip uses Android’s stopwatch and a
sleep icon for naps. Android decides whether the chip appears and how much
time fits. If available, enable **Live updates** in Android’s settings for Bubsie.

A partner’s timer appears silently with its local start time and a running
clock. Background sync updates the same notification. Automatic pinning is
off by default. With **Show in status bar** and Android Live Updates enabled,
the first time you tap a partner’s timer for each baby, Bubsie asks whether
to pin this and future partner timers for that baby. Change your choice in
**Settings → Timer notifications**. Android’s Live Updates switch takes
precedence. Android controls whether the elapsed time actually appears.

Expand the notification and tap **Pin** or **Unpin** to override that choice
for just the current interval. On a partner’s feed or pump,
the pin action takes the third button slot. Open Bubsie to switch sides.
Pausing stops the chip. Dismissing a notification hides that interval without
stopping the timer. The lock screen gets a generic timer unless you enable
**Show details when locked**.

Set up [partner timer updates](#android-background-timer-updates) to receive
starts and stops while Android has put Bubsie to sleep.

### Day and timers

Add **Day and timers** from the Android widget picker after signing in. It
shows today's totals for feeds, sleep and diapers above a button for each. It
replaced the original Bubsie widget and kept its class name, `CareWidget`, so
copies already on a home screen turn into it. Renaming the class would remove
them.

Hold the widget and tap the pencil to choose which totals and buttons it
shows. At least one stays on. The choice belongs to that one widget.

Resize it from one cell to the whole screen.
[CareLayout.kt](android/src/main/kotlin/app/bubsie/mobile/CareLayout.kt) picks
the arrangement: totals above buttons, a pair for each kind, one row, one
column or two columns. When everything chosen doesn't fit, the totals go
first, then the later buttons. With only totals chosen, one cell shows one at a
time, and a tap anywhere turns to the next.

### Day stats and Timer starter

These two widgets show half of Day and timers each. Day
stats shows the home page's three totals. Resize it to a row or a column.
When three don't fit, tap the dots for the next ones. Tap anywhere else to
open Bubsie.

Timer starter shows the home page's three log buttons. Tap Feed or Sleep to
start that timer without opening Bubsie, then Done to finish it. Done ignores
taps for two seconds after a start. Diaper logs straight away and offers Undo
for eight seconds. Each button logs what it shows. When there's no room for
that text, TalkBack still reads it. A timer paused from its notification
stays on the widget, and Done finishes it.

To change how a widget looks, hold it and tap the pencil. **Backdrop** fills
the widget with a solid background and moves the blobs or buttons in from its
edges. **Baby’s name** shows whose day it is. It starts off for one baby and on
for several. A widget too short for both shows the timer without the name.
**Theme colors**, on Android 12 and later, takes its colors from
the wallpaper. A new wallpaper can take five minutes to show, or half an hour
if Timer starter is the only widget. **Blob
shape** swaps Bubsie's blobs for an icon shape. Android doesn't let apps read
the shape chosen on a Pixel, so the list holds the same five. Phones with a
different icon shape of their own, which Android does share, offer that too.

Android 11 and earlier show these settings while you place the
widget, and leaving without saving cancels the placement.

All three widgets follow the selected baby and the app's theme. They hide every
total, name and timer while the phone is locked. If Android delays or misses
the unlock broadcast, tap the hidden widget to bring them back. Between
syncs they work from the copy the app last saved.

- [home_widgets.rs](src/app/home_widgets.rs) saves the facts and turns them
  into wording at the moment of drawing. "1h 20m ago", the day's total, a
  running sleep and the theme stay right while Bubsie is closed. Put wording
  and rules there.
- [WidgetPainter.kt](android/src/main/kotlin/app/bubsie/mobile/WidgetPainter.kt)
  draws text, icons and blobs with the app's own fonts, colors and shapes.
  The launcher lays out everything else, because it can give a widget less
  room than it reports.
- A tap shows its result at once, then runs through the same job as the
  tiles and notifications. Bubsie answers each tap by its ID, and the widget
  shows any failure on the button itself. It never uses a toast, because
  Android hides those when notifications are off.
- A logged diaper, an Undo, or a timer finished before Bubsie answered has
  been shown as done, so it holds however late, often or out of order it
  arrives, for up to a day. The widget sends it again if Android loses the
  job. A diaper is saved with the time of its tap, and an undone one never
  comes back.
- A timer start or a Done rolls back after 20 seconds without an answer.
  Bubsie refuses it from 18 seconds, a limit the tap itself carries, so
  "Not saved" stays true.
- Taps belong to the account they were made in. Signing out, deleting the
  account or choosing another server clears them, along with commands Android
  has not delivered yet. Another baby or an expired session keeps them.
- An alarm that never wakes the phone redraws Day stats about every five
  minutes. It also catches midnight and the evening theme change. A copy
  that is 25 minutes old, from yesterday, from another time zone or from
  before an update starts Bubsie in the background to save a new one.

[WidgetPathTest.kt](android/src/test/kotlin/app/bubsie/mobile/WidgetPathTest.kt)
sends taps as a launcher does and answers as Bubsie does, then reads what the
widget shows. Add a case there for any new way a tap can fail.

The layout tests compare every size with
[widget-mockup.txt](android/src/test/resources/widget-mockup.txt), which
holds the approved design's own answers.
[WidgetFitTest.kt](android/src/test/kotlin/app/bubsie/mobile/WidgetFitTest.kt)
draws all three widgets at real home screen sizes. It fails if the backdrop hides or
cuts off a blob, its "ago" line, or any part of a timer card that fits without
it. A blob may still lose its last line, such as "4 oz · Bottle", to the
padding.
[CareWidgetTest.kt](android/src/test/kotlin/app/bubsie/mobile/CareWidgetTest.kt)
lays out every mix of totals and buttons at every size. The device tests check privacy, spacing and touch targets, and that
the widget picker's pictures match the widgets. With an emulator or phone
connected, run

```sh
cd apps/rune/android
./gradlew testDebugUnitTest connectedDebugAndroidTest
```

If a design change makes the pictures out of date, copy the new ones from the
app's files directory into `res/drawable-xhdpi` and `res/drawable-night-xhdpi`.

### Building for Android

Install JDK 21 and Android command-line tools. JDK 17 builds the app but can’t
run the voice tests. Set `ANDROID_HOME`
and put `sdkmanager` and `adb` on your path.

```sh
rustup target add aarch64-linux-android
sdkmanager "platforms;android-37.0" "build-tools;36.0.0" "ndk;29.0.14206865"
pnpm rune:android
adb install -r apps/rune/android/build/outputs/apk/debug/Bubsie-debug.apk
```

`pnpm rune:android` produces an ARM64 debug APK for Android 8.0 (API 26)
or later. For an Intel emulator, install the `x86_64-linux-android` Rust
target and pass `-Pabis=x86_64` to Gradle. To include ARM64, x86-64 and
32-bit ARM in the release APK and App Bundle, run

```sh
rustup target add x86_64-linux-android armv7-linux-androideabi
cd apps/rune/android
./gradlew assembleRelease bundleRelease -Pabis=arm64-v8a,x86_64,armeabi-v7a -PbuildNumber=2
```

The unsigned APK and App Bundle are in `build/outputs/apk/release` and
`build/outputs/bundle/release`. Sign the Play bundle with the upload key.
Set `-PwebHost=family.example.com` to change the verified app-link host.
To sign as you build, set `ANDROID_UPLOAD_KEYSTORE_FILE`,
`ANDROID_UPLOAD_ALIAS`, `ANDROID_UPLOAD_STORE_PASSWORD` and
`ANDROID_UPLOAD_KEY_PASSWORD`.

### Google Play

Updates follow the web release, because the app needs the API it was
released with.

1. Add a `@bubsie/web` changeset to any pull request that changes the app.
   An empty changeset doesn't make a release, so Play users won't get it.
2. Merge the **Version Packages** pull request and wait for CD.
3. Run **Deploy** for `production`. When it finishes, it calls the
   [Google Play workflow](../../.github/workflows/play.yml), which builds the
   newest `@bubsie/web` tag, signs it and puts it on the internal track.
4. Try that build on a phone, then run **Google Play** with `promote`. Add
   what's new. Set `percent` below 100 to start with a share of people, and
   run it again to raise the share.

The version is the web release's, and the build number is the number of
commits up to its tag. Running `publish` again for the same release changes
nothing. Follow the [first release steps](android/GooglePlay.md) once.

The [Bubsie Voice experiment](android/VOICE.md) has a separate Android
package. It adds Ask Bubsie, on-device Gemini Nano and two opt-in AppFunctions.
[One switch in Settings](android/VOICE.md#turn-voice-off) turns all of it off.

## iOS

On an Apple silicon Mac, you can run the shared suite and the iOS
AuthenticationServices request tests with the macOS SDK and Mac Catalyst.
These tests leave the system passkey prompt closed.

```sh
rustup target add aarch64-apple-ios-macabi
IPHONEOS_DEPLOYMENT_TARGET=16.0 TZ=America/New_York cargo test --manifest-path apps/rune/Cargo.toml --locked --target aarch64-apple-ios-macabi --lib
```

Open [Bubsie.xcodeproj](ios/Bubsie.xcodeproj) on a Mac with full Xcode.
Select Xcode under Settings → Locations → Command Line Tools and install
the matching iOS runtime under Settings → Components. The command-line
equivalent after first launch is `xcodebuild -downloadPlatform iOS`.
Apple's asset catalog compiler needs this runtime for device builds too.

The iOS 16+ Xcode target compiles Bubsie and Rune as a static library
using Cargo. It links the app against UIKit and Metal and packages the
icons, scene configuration and privacy manifest. Install the Rust targets
before building in Xcode or from the repository root.

```sh
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
pnpm rune:ios --target sim --out apps/rune/target/simulator
pnpm rune:ios --target device --release --ipa --out apps/rune/target/device
```

For an Intel Mac, use `x86_64-apple-ios` and `--target sim-x86_64`.
Simulator bundles are ad hoc signed. A release device build also saves
`Bubsie.xcarchive` and its matching dSYM alongside the app. Without
signing options the IPA and archive are unsigned. To install directly on
a phone, use a development or Ad Hoc signing identity and a provisioning
profile for `app.bubsie.mobile` that includes the device, Push Notifications
and Associated Domains. Use a second profile for `app.bubsie.mobile.timers` on the same team.

```sh
pnpm rune:ios --target device --release --ipa --build-number 2 \
  --sign "$IOS_SIGNING_IDENTITY" --provisioning-profile "$IOS_PROFILE" \
  --timer-profile "$IOS_TIMER_PROFILE" --out apps/rune/target/device
```

### iPhone Action button

Sign in, select a baby and let recent logs load. On iPhones with an Action
button, open **Settings → Action Button**, swipe to **Shortcut**, then tap
**Choose a Shortcut**. Select **Log Baby Care** under Bubsie. Press and hold
the button to start or finish sleep, log a wet diaper, start breastfeeding
on either side or start pumping. Cancelling the menu saves nothing.

For one frequent action, create a shortcut in **Shortcuts**, add Bubsie’s
**Log Baby Care** and tap **Care action** to pick a favorite. Name and save
the shortcut, then select it in Action Button settings. Leave the action
empty to keep the menu.

iOS requires local authentication. The shortcut runs in the background
for the selected baby and server. Siri can read the result aloud. A wet diaper can save
offline. Starting a timer requires a connection. If the action times out,
check the log before trying again.

Run `sh apps/rune/ios/tests/quick-log.sh` on a Mac with Xcode to test both
paths with simulated journal replies. Testing the button requires an iPhone.

### Home Screen widgets

On iOS 17 or later, sign in, select a baby and wait for recent logs to load.
Hold the Home Screen, choose **Edit → Add Widget** and search for Bubsie.
**Day stats** shows today's totals. Medium and large add recent activity.
**Timer starter** and large Day stats let you log the diaper shown, start
a feed or sleep, and tap **Done** on a running timer.

Buttons run in place after local authentication. Bubsie checks the selected
family and recent logs before saving. During an outage it can queue a diaper for a
verified family. Starting a timer or finishing a synced timer needs a fresh
read. Check the app before retrying a tap that didn't update the widget.

WidgetKit schedules updates about five minutes apart. The timeline ends with
a private placeholder at midnight or after 30 minutes without a fresh read,
whichever comes first. Open Bubsie to refresh it. iOS controls the exact
refresh time and redacts sensitive views according to device privacy settings.
The gallery uses sample data. Both targets need the App Group described below.

On a Mac, run `apps/rune/ios/tests/check-home.sh` from the repository root to
check the Swift timeline and button requests against a synthetic Rune snapshot.

### Siri, Shortcuts and timers

Sign in, select a baby and let recent logs load. Say “Start sleep in Bubsie”
or open Shortcuts → Bubsie to log diapers, bottles or pumped milk, start
breastfeeding or pumping, switch sides, finish sleep or ask about care.
These actions can run in the background on an unlocked iPhone. Amounts are
in milliliters. For spoken answers, named shortcuts, Personal Requests and
physical testing, see [Siri on HomePod](ios/HomePod.md).

On iOS 17 or later, allow Live Activities to see running timers on the Lock
Screen or hold the Dynamic Island to stop a timer or switch nursing sides.
**Settings → Live Activities** chooses which timers appear there. It is
hidden on iOS 16.

Care questions use [the shared assistant](ASSISTANT.md) with the selected
baby’s recent logs, pending changes, device time zone and volume preference.
“What did I miss” starts at your last recorded entry. Answers can omit older
history and changes that haven’t synced to this device.

### Lock Screen and Control Center on iPhone (iOS 18+)

1. Install Bubsie from TestFlight, or open `ios/Bubsie.xcodeproj`, select
   your iPhone and run the **Bubsie** scheme. The app and its bundled timer
   extension both need the `group.app.bubsie.mobile` App Group. In Bubsie,
   choose your server, sign in, select a baby and let recent logs load.
2. Touch and hold the Lock Screen, unlock if prompted, then tap **Customize**.
   Choose **Lock Screen** if asked. Tap **−** on a bottom shortcut, then **+**
   in the empty slot. Search for **Bubsie** and select **Start sleep**,
   **Log wet diaper** or **Start feed**. Tap **Done** and select the wallpaper.
   In Control Center, tap **+ → Add a Control** to find the same buttons.
3. Press and hold the shortcut. Unlock the iPhone when prompted to record
   the action for the currently selected baby. **Start feed** starts
   breastfeeding on the suggested side. Check the log before retrying.

The buttons show no names, timers or log details. Live Activities have their
own visibility settings. A wet diaper can queue offline for a verified
profile. Timer starts need a current server check. If the profile or latest
entry changed, check the selection and logs in Bubsie before trying again.
Use a signed physical iPhone to test Face ID, passcode cancellation and
protected storage after a restart.

### TestFlight

Use an enrolled Apple Developer team. For an organization, the Account
Holder starts [Apple enrollment](https://developer.apple.com/enroll/) with
two-factor authentication and selects **Company / Organization**. Match
the registered name to [Apple’s D‑U‑N‑S lookup](https://developer.apple.com/enroll/duns-lookup/).
Apple verifies the organization, work contact and authority to sign before
the agreement and membership purchase. Use the organization’s team in
Xcode and App Store Connect after activation.

Register `app.bubsie.mobile` with Associated Domains. Register the
`app.bubsie.mobile.timers` extension on the same team. Enable the
`group.app.bubsie.mobile` App Group for both targets. Create the iOS app record in App Store
Connect if it doesn't already exist. Choose the team under Signing &
Capabilities, select Any iOS Device, then use Product → Archive and
Distribute App → App Store Connect. Choose a build number higher than
the last upload for this version.

For a command-line upload, sign in to Xcode or set `ASC_KEY_PATH` to
the absolute path of an App Store Connect team API key and provide
`ASC_KEY_ID` and `ASC_ISSUER_ID`. Keep the private key outside this
checkout. The team needs access to signing and App Store Connect.
This command requests automatic signing and uploads the build to Apple.

```sh
pnpm rune:ios --target device --release --build-number 2 \
  --team-id "$APPLE_TEAM_ID" --testflight
```

The upload leaves the App Store release unpublished. Keep the archive
and dSYM for crash reports. Use the [TestFlight guide](ios/TestFlight.md)
for the beta description, tester instructions, review access and public
invitation. Apple reviews the first build before external testing.

When testing on a host without verified links, enter the email code in
the app. Test both app return and code entry before rolling out the build.

## Verified links and native passkeys

Both apps use `app.bubsie.mobile`. The web service returns empty association
lists until configured. Set these optional environment variables on the
installation serving the app, then restart the services.

| Variable                                | Value                                                                           |
| --------------------------------------- | ------------------------------------------------------------------------------- |
| `BUBSIE_WEB_APPLE_TEAM_ID`              | The signing team’s 10-character Apple Developer Team ID                         |
| `BUBSIE_WEB_ANDROID_CERTIFICATE_SHA256` | The Android app signing certificates’ SHA-256 fingerprints, separated by commas |
| `BUBSIE_API_ANDROID_CERTIFICATE_SHA256` | The same fingerprints, used to verify the Android passkey origin                |

For Play-distributed builds, list every app signing certificate Play shows. Keep
debug certificates out of production. The iOS signer derives `applinks`
and `webcredentials` from `BUBSIE_MOBILE_WEB_URL`. Check that the host
matches `BUBSIE_API_WEB_URL` and the Android `webHost` setting. Serve
`/.well-known/apple-app-site-association` and `/.well-known/assetlinks.json`
as JSON over HTTPS without redirects. With the two web settings exported
locally, run `pnpm rune:check-links` to check the deployed files against
the release identities. It reads `BUBSIE_MOBILE_WEB_URL` or defaults to
`https://bubsie.app`. This check does not contact a store or change a server.

## Sharing timers with another caregiver

Sign in to the same household on the same server and select the same baby.
While both apps are visible and online, either caregiver can start, pause,
resume or finish a sleep, feed or pump timer. Switching breast or pump sides
ends one interval and starts another. Pausing freezes the elapsed time.
Resuming starts a new interval, so time on a break stays out of the totals.
Removing a baby stops running and paused timers. Restoring the baby keeps
the history and leaves those timers stopped.

For self-hosting, apply `20261230032406_shared_caregiver_timers` with
`pnpm db:migrate` before upgrading the API and clients. Each API process
uses one PostgreSQL `LISTEN` connection. Use a direct connection or session
pooling. Allow authenticated POST requests to `/graphql` to wait at least
26 seconds and disable proxy caching. No extra ports or push service are
needed.

The `householdChanges` query waits up to 20 seconds for a new opaque
revision. A committed change wakes the household's clients, which read
their profile and recent events again. Reconnecting or reopening the app
also fetches current data. The usual 30-second refresh continues if the
connection drops or the API is older. Older clients see the end of a
paused interval. If one of them starts the same kind of timer, the server
finishes the paused one at that time. Upgrade the API to sync new pause and
resume commands.

Offline changes stay in the journal. If two caregivers start the same kind of
timer for one baby at once, review the conflicting entry before retrying.

### Background updates for partner timers

Each phone asks the signed-in API which services are available. On the official
service the app uses the hosted provider with the device’s permission. For
a self-hosted server, choose **Enable background updates** or **Keep off** on
each receiving phone. Changing the project or switching between direct and
relayed delivery requires a new choice. An existing ntfy selection stays in
place while that service is enabled.

**Settings → Timer notifications** on Android and **Settings → Live Activities**
on iPhone let you turn updates off and select Sleep, Feed or Pump independently.
A disabled server shows an explanation instead of a switch. Timers still work
and the log refreshes when you open Bubsie. A partner’s start or stop may
arrive late while the app is closed. Offline devices, revoked OS permission,
battery restrictions and push throttling can delay delivery even when enabled.

Configure the API and restart it before testing. The API image applies the
database migrations at startup. For source deployments run `pnpm db:migrate`.
Keep signing keys, service accounts and relay tokens on the API only. Do not
include them in the web config, phone builds, URLs or request logs.

- Set `BUBSIE_API_TIMER_PUSH_ENABLED=false` to disable all timer push.
  This also disables the bundled ntfy subscription routes. Set
  `BUBSIE_TIMER_RELAY=0` to disable only ntfy.
- For direct Android delivery, add `app.bubsie.mobile` to your Firebase project,
  enable the FCM HTTP v1 API and allow a service account to send messages.
  From the matching Android client in `google-services.json`, use
  `mobilesdk_app_id` for `BUBSIE_API_FCM_APP_ID` and the client API key for
  `BUBSIE_API_FCM_API_KEY`. Restrict the client key to the Android app and
  its distribution certificate. Set `BUBSIE_API_FCM_SERVICE_ACCOUNT` to the
  complete service account JSON from the same project. Only the client
  settings are returned at sign-in. Google gets a random refresh signal
  and an installation ID. The phone fetches the current timers from your API.
- For an iOS build signed by your own team, use `BUBSIE_API_APNS_CREDENTIALS`.
  Supply one JSON object containing `teamId`, `keyId`, `bundleId`, `privateKey`
  (the PEM contents of the APNs signing key) and `sandbox` (true only for
  development provisioning). Enable Push Notifications on the main App ID
  and refresh its profile. A Firebase project alone cannot send ActivityKit
  updates to the App Store build.
- To use the Bubsie provider instead, configure an issued
  `BUBSIE_API_FCM_RELAY_TOKEN` or `BUBSIE_API_APNS_RELAY_TOKEN` for each
  desired platform. These require a matching key on the hosted provider.
  Configure one route per platform. An incomplete local project never falls
  back to the relay. The relay sees server IP, delivery timing and a routing
  identifier. It also sees the iOS activity action. It receives no names,
  journal credentials or readable care details.
- The hosted operator can accept relayed requests by configuring the direct
  providers and adding per-server random secrets to
  `BUBSIE_API_FCM_RELAY_CLIENTS` and `BUBSIE_API_APNS_RELAY_CLIENTS`
  (comma-separated, e.g. one `openssl rand -hex 32` value per deployment).
  Keep these lists empty to accept only your own users. Relay clients use
  HTTPS on the official API origin. Android clients discover the relay project
  at server startup. If discovery fails, check the configuration and restart.

iOS 17.2 and later can start a Live Activity remotely. Apple requires a visible
start alert. Bubsie requests no sound. iOS decides whether to show the activity
on the Lock Screen or Dynamic Island and limits its duration. A separate
activity token lets a stop dismiss it. The device and selected server share
an encryption key for the activity. A locked iPhone can return a token for
that event without reading the journal. Earlier iOS versions sync on reopen.
The server removes expired registrations after 30 days without renewal.

For a smoke test, lock one partner’s phone, start a sleep timer on the other,
then stop it. Check for one silent timer, elapsed time from the original start
and removal on stop. Repeat with updates disabled and verify catch-up on open.
Run `ios/tests/timer-envelope.sh` from `apps/rune` on macOS to check the server
payload against CryptoKit without using a real account.

### Android background timer updates

With Firebase configured, allow notifications and choose **Background updates**.
No receiver app is needed. The following steps are for **Receive with ntfy**
on each receiving phone.
Use the latest Bubsie from Google Play and allow its notifications.

1. In **Settings → Timer notifications**, choose the timer types to show.
   Note the server address shown under **Partner timers**. The hosted
   service uses `https://api.bubsie.app`.
2. Install [ntfy](https://ntfy.sh/). In ntfy's settings, set **Default
   server** to that address and leave **Enable UnifiedPush** on. This setting
   also applies to new subscriptions from other apps. Existing subscriptions
   keep their original server.
3. In Bubsie turn on **Receive with ntfy**. Open ntfy once more to start
   delivery. Check for Bubsie in its subscriptions. If Android restricts
   ntfy in the background, allow it to run unrestricted. You can hide
   ntfy's service notification in Android settings. Keep instant delivery on.
4. Have another caregiver start a sleep timer with Bubsie off screen.
   Check that one silent timer appears, counts from the original start,
   and disappears when either caregiver finishes it. If you changed the
   server after registering, turn **Receive with ntfy** off and on again.

Bubsie never posts a listening notification. Without push it follows the
server connection while Android lets the process run. Network loss, force
stopping either app or battery restrictions can delay a start or stop.
Reopen Bubsie to fetch the current timers.

#### Hosting the receiver

The Docker API image runs a private [ntfy](https://docs.ntfy.sh/) process
on container loopback. Route the entire API origin to that container,
including WebSocket upgrades and unbuffered streaming GETs. The public
relay accepts only ntfy UnifiedPush subscription paths. Publishing stays
on loopback. Run one API replica per installation for this feature, since
ntfy keeps its subscriptions and 15-minute message cache in memory.
Set `BUBSIE_TIMER_RELAY=0` on the container to disable it. For a development
API outside Docker, start ntfy on `127.0.0.1:8091` with the options in
[the API entry point](../api/start.sh) and set `BUBSIE_TIMER_RELAY=1`.
No Firebase project, external push server or Cloudflare worker is needed.

The API queues one encrypted sync hint per partner device when a timer
changes. PostgreSQL signals the worker on commit. A failed publish retries
after 30 seconds. The phone checks its signed-in family and reads the latest
timers, so delayed hints cannot replay an old start. The relay sees delivery
timing and a random topic, never the child's name, timer, or credentials.
Registrations expire after 30 days without renewal. Turning off the setting
removes the local subscription even offline.

## Offline storage and testing

Apply the event sync migration and deploy the API before upgrading the apps.
An app that is newer than its server keeps new logs on the device and says
the server needs an update. They sync once the API is deployed.
The iOS app and widget profiles both need the `group.app.bubsie.mobile`
App Group. Extensions pass scoped actions to the host. Only the host holds
the journal and credentials. Android jobs and iOS background refresh request
replay when the OS allows it. Opening the app also wakes replay.

On the first native launch, Bubsie imports `journal.json` into `queue.json`
and removes the old file after committing the new one. Unsent edits without
a trustworthy revision need review. A conflict stops that entry’s queue.
Work for a removed child stays attached to that child until discarded.

Switching sides, resuming after a pause or restarting a timer can create
several entries while offline. A new timer waits for the previous one of
the same kind for that baby to stop or be deleted on the server. If the stop
conflicts with another caregiver’s edit, Rune shows the server timer and
keeps the unsynced changes for review. **Use server copy** lists the linked
entries before you confirm. Confirming discards their local changes together.
Cancel to keep them. Refresh before making a new edit. On every platform,
the last known server timers remain available offline until the next refresh.

See the [protocol and bounded model](../../docs/offline-sync/README.md).
Run `cargo test --locked --manifest-path crates/offline-sync/Cargo.toml`
from the repository root for the replay traces and storage crash test.

Native credentials use Rune’s system credential store. The app saves a
local journal before syncing event changes. Both mobile apps exclude
this journal from device backups, so sync pending changes before
replacing a device or uninstalling Bubsie. The browser keeps a separate
Rune session, a local snapshot and a queue for each tab. An open tab can
recover a closed tab’s changes by acquiring its Web Lock. The Rune worker
caches the versioned app shell only. Account setup, passkeys, invitations
and saving growth measurements require a connection.

```sh
cd apps/rune
node --test scripts/testflight.test.mjs
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
TZ=America/New_York cargo test --locked --lib
```

With an **isolated** local database, API, Mailpit and built browser app,
run the end-to-end suites from the repository root. They create disposable
test families, pair a station, write sample records and delete test accounts.
To also test switching servers, start a second web and API service with
its own database and signing key, then set `BUBSIE_TEST_SECOND_WEB` to
its web origin before running both suites.

```sh
export BUBSIE_TEST_WEB=http://localhost:3000
export BUBSIE_TEST_MAIL=http://127.0.0.1:8025
TZ=America/New_York cargo test --manifest-path apps/rune/Cargo.toml --locked --lib --features live-tests,android-voice
pnpm exec playwright install chromium webkit firefox
BASE_URL="$BUBSIE_TEST_WEB" MAILPIT_URL="$BUBSIE_TEST_MAIL" pnpm exec playwright test --config=e2e/rune.config.ts --workers=2
```

Browser tests exercise a normal canvas, the accessible tree, browser
history and offline recovery on Chromium, Firefox and WebKit, including
mobile Chrome and Safari emulation. Chromium also exercises a virtual
WebAuthn authenticator. Signed app links, native credentials and assistive
technology should also be checked on provisioned devices before distribution.

### Checking the entry editor

The [browser tests](../../e2e/rune.test.ts) check that the sheet covers the
log and keeps its actions visible. The [Rune tests](src/runtime_tests.rs)
also check the slide-up motion, reduced motion, keyboard clearance and scroll
position after dismissal. To run just the browser editor check on the
isolated stack above, use

```sh
BASE_URL="$BUBSIE_TEST_WEB" MAILPIT_URL="$BUBSIE_TEST_MAIL" \
  pnpm exec playwright test -c e2e/rune.config.ts --workers=2 \
  -g 'editing on Home slides'
```

For a local screenshot with sample data, run the optional Rune scene
runner from the repository root. The scene starts without opening your
saved family log. Use `nap` for the same screen with the sheet closed.
Other examples include `edit-feed`, `edit-diaper`, `quick`, `week`,
`station`, `growth`, `privacy` and `delete-account`.

```sh
cargo run --manifest-path apps/rune/Cargo.toml --locked --features scenes --bin bubsie -- \
  --scene edit-sleep --size 449x910 --scale 2 --settle --snap /tmp/bubsie-edit.png
```
