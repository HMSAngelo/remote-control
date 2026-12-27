# Windows installer update channel

Install Royal Air Force v1.9.8 or later with Setup once. Earlier Windows builds
cannot install from this channel. On each computer use Settings → Check for
updates; trusted remote administration can also request it when the destination
has a running service and no conflicting session. Local updates may request UAC.

Promote subsequent Windows releases using
`.github/scripts/build-setup-manifest.mjs BEFORE SETUP VERSION TAG OUTPUT`, with
the existing update signing key provided privately as `UPDATE_SIGNING_KEY`.
`BEFORE` is a copy of the current publicly served latest.json. Use the matching
`raf-vVERSION` tag. Upload Setup and the new latest.json together; verify both
assets and only then designate the release as latest. Do not upload a standalone
binary. The existing Android manifest entry stays intact.

Installer updates are distinct from the signed legacy binary channel: the
signature binds the Windows Setup artifact type, version and SHA-256. The worker
checks the registered install path and installed version, locks and rechecks the
download before running Setup, and verifies the installed version afterwards.
Update mode skips re-registering the service and re-installing the display
driver. The service is started again when required. Remote requests return a
success receipt only after the new binary and service helper respond.
