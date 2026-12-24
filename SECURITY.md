# Security

Emberfield reads Google Cloud credentials and talks to your Firestore databases, so reports of
security problems are taken seriously and handled in private first.

## Reporting a vulnerability

Use GitHub's private vulnerability reporting: on this repository open **Security**, then
**Report a vulnerability**. Please do not open a public issue for a security problem.

Include what you did, what happened, the version (Settings, About) and the operating system.
You will get an answer within seven days. A fix is released before the details are published,
and the report is credited unless you ask otherwise.

## Supported versions

The latest release. There are no back-ported fixes.

## What the app does with your data

- Requests go to the Firestore and Google Cloud APIs of the database in use, and nowhere else.
  There is no telemetry and no update check.
- Service account keys are kept in the operating system's keychain, not in a file of the app's.
  gcloud credentials are read where gcloud keeps them and are not copied.
- A Google Cloud connection is read-only in this version: no write is sent to one.

## Checking a download

Every release lists a `SHA256SUMS` file. Once this repository is public, each installer also
carries a signed build provenance statement, which shows it was built by this repository's
workflow from the tagged commit:

```sh
sha256sum -c SHA256SUMS --ignore-missing
gh attestation verify Emberfield_<version>_amd64.deb --repo copyleftdev/emberfield-studio
```

The installers are not yet signed with an Apple or Microsoft certificate, so macOS and Windows
warn before the first start.
