# Troubleshooting

[← Back to README](../../README.en.md)

## macOS: "clp is damaged and can't be opened"

When you download an app that has no Apple signature or notarization through a browser, Gatekeeper may show this message. The file is not actually damaged.
**Do not click "Move to Trash". Click "Cancel"**, then run the following in Terminal.

```sh
xattr -cr /Applications/clp.app
```

(This removes the "quarantine" mark added at download time. Change the path to where you placed `clp.app`.) Then open the app again.

Since v0.1.1 the app carries an ad-hoc signature, so the message may change to "the developer cannot be verified". In that case you can open it in either of these ways:

- Right-click `clp.app` → "Open" → "Open"
- Open "System Settings → Privacy & Security" and press "Open Anyway" near the bottom

You only need to do this once. Versions installed through the in-app update do not show this warning.

## macOS: Pasting doesn't work

Automatic pasting needs the Accessibility permission. Check that clp is switched on under "System Settings → Privacy & Security → Accessibility". The permission can be reset after an update or a rebuild; if so, remove clp from the list and add it again.

## Windows: SmartScreen warning

Because the app is not code-signed, a warning appears on first launch or when the file is passed to another PC through a browser or similar. Choose "More info" → "Run anyway", or open the file's properties and select "Unblock".

## Can't paste into a particular app

clp running with normal privileges cannot paste into an app that is running as administrator.

## Detected by antivirus software

Because clp uses a global hotkey, key sending and clipboard monitoring, antivirus software may flag it by mistake.

## Start at login stopped working

"Start at login" registers the location of `clp.exe` from when you turned it on. If you moved the file, launch it from the new location and toggle the switch off and on again in settings.

---

If this doesn't solve your problem, please tell us in [Issues](https://github.com/equinox79/clp/issues).
