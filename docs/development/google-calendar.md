# Google Calendar client

The calendar (ADR-064, [calendar.md](../architecture/calendar.md)) needs an
OAuth 2.0 client in a Google Cloud project of the maintainer. A build
without one shows "Google Calendar cannot be linked in this build".

## Creating the client (once)

1. In the [Google Cloud console](https://console.cloud.google.com/),
   create (or pick) a project for sotyware.
2. **APIs & Services › Library:** enable the **Google Calendar API**.
3. **Google Auth Platform › Branding** (the OAuth consent screen): app
   name `sotyware`, support email, the privacy notice
   `https://github.com/casualsoty/sotyware/blob/main/docs/user/privacy.md`
   as privacy policy, audience **External**.
4. **Data access:** add the scopes
   `https://www.googleapis.com/auth/calendar.calendarlist.readonly` and
   `https://www.googleapis.com/auth/calendar.events`, and nothing else
   (`model::SCOPES`).
5. **Audience:** while the app is in *Testing*, add each Google account
   that may link (at most 100). Google ends a test user's link after 7
   days: they must link again.
6. **Clients › Create client:** type **Desktop app**. Keep the client id
   and the client secret (Google treats a desktop client's secret as
   public: it ships in every copy; PKCE protects the sign-in).

To let anyone link without the 7-day limit, publish the app and have it
verified by Google for these (sensitive) scopes: Google reviews the
privacy notice, a homepage and a video of the sign-in. Not done yet.

## Building with it

- **Releases:** set the repository **variables** (not secrets)
  `SOTYWARE_GOOGLE_CLIENT_ID` and `SOTYWARE_GOOGLE_CLIENT_SECRET`. The
  build steps of `release-build.yml`, `release.yml` (Linux) and
  `macos.yml` pass them to `npm run build:release`, which compiles them in
  (`option_env!` in `calendar/google.rs`).
- **Locally:** export both before `npm run tauri dev` or a build. A debug
  or test-profile build also reads them when it starts, with
  `SOTYWARE_GOOGLE_AUTH_URL`, `SOTYWARE_GOOGLE_TOKEN_URL`,
  `SOTYWARE_GOOGLE_REVOKE_URL` and `SOTYWARE_GOOGLE_API_URL` to point at a
  fake Google (HTTPS, or HTTP to 127.0.0.1).

The unit and end-to-end tests (`cargo test calendar`) run against a fake
Google in process and need none of this.
