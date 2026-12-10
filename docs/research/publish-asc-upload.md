# App Store Connect API: build upload, processing, TestFlight and App Review (asc-upload)

Research for `crates/macbox-publish`. Goal: upload a Linux-built, App Store-signed `.ipa` to App Store Connect (ASC), wait for processing, set export compliance, add the build to TestFlight groups, and submit it for App Review. Everything below is read-only research (2026-12-10). Nothing was live-tested against Apple.

**Main answer.** An official, documented REST upload flow exists: `buildUploads` + `buildUploadFiles`, added in App Store Connect API 4.1. It needs only an ASC API key (ES256 JWT) and plain HTTPS, so it works from Linux. It replaces Transporter. The Linux Transporter is not a usable fallback, because on Linux it requires an `AppStoreInfo.plist` that only `xcodebuild` on a Mac can produce.

## Evidence tiers and sources

| Tag | Meaning | Source |
|---|---|---|
| **[SPEC]** | Apple's official OpenAPI spec, `openapi.oas.json`, `info.version` **4.6.1**, from `https://developer.apple.com/sample-code/app-store-connect/app-store-connect-openapi-specification.zip` (downloaded 2026-12-10). Cited as `spec#/json/pointer`. | Apple, normative |
| **[DOC]** | Apple documentation page about this exact resource (URL given) | Apple, normative |
| **[ANALOG]** | Apple doc for a *different* upload resource (screenshots, asset packs) that uses the same reservation, upload and commit pattern. It probably applies to builds, but that is not stated. | Apple, inferred |
| **[3P]** | Third-party code or reports: xtool PR #327, asc-ipa-uploader | Community, verify |
| **[UNKNOWN]** | Not found in any source. Design so it can be checked. | — |

Primary URLs:
- Build uploads collection: https://developer.apple.com/documentation/appstoreconnectapi/build-uploads
- 4.1 release notes: https://developer.apple.com/documentation/appstoreconnectapi/app-store-connect-api-4-1-release-notes
- JWT: https://developer.apple.com/documentation/appstoreconnectapi/generating-tokens-for-api-requests
- Rate limits: https://developer.apple.com/documentation/appstoreconnectapi/identifying-rate-limits
- HTTP status codes: https://developer.apple.com/documentation/appstoreconnectapi/about-the-http-status-code
- Upload pattern (analog): https://developer.apple.com/documentation/appstoreconnectapi/uploading-assets-to-app-store-connect
- WWDC25 session 324 "Automate your development process with the App Store Connect API": https://developer.apple.com/videos/play/wwdc2025/324/
- ASC Help "Upload builds": https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds
- Transporter User Guide 4.3: https://help.apple.com/itc/transporteruserguide/en.lproj/static.html
- Xcode Help "Archive export files": https://help.apple.com/xcode/mac/current/en.lproj/deva1f2ab5a2.html
- xtool PR #327 (open, not merged; diff fetched 2026-12-10): https://github.com/xtool-org/xtool/pull/327
- asc-ipa-uploader (Node, zero dependencies): https://github.com/xxhshenqi/asc-ipa-uploader

---

## 1. Authentication: JWT (ES256)

[DOC generating-tokens-for-api-requests]

- **Header:** `{"alg":"ES256","kid":"<Key ID>","typ":"JWT"}`. "All JWTs for App Store Connect API must be signed with ES256."
- **Payload, team key:** `{"iss":"<Issuer ID UUID>","iat":<unix>,"exp":<unix>,"aud":"appstoreconnect-v1","scope":[...] (optional)}`.
- **Payload, individual key:** `{"sub":"user","iat","exp","aud":"appstoreconnect-v1"}`. There is **no `iss`**; `sub` is always `"user"`. Individual keys "aren't able to use Provisioning endpoints, access Sales and Finance, or notaryTool" ([DOC creating-api-keys-for-app-store-connect-api](https://developer.apple.com/documentation/appstoreconnectapi/creating-api-keys-for-app-store-connect-api)).
- **Lifetime:** ASC computes lifetime as `exp - iat`. Above **20 minutes (1200 s)** it rejects the token for most requests. Long-lived tokens (up to 6 months) are accepted only if the scope is GET-only and lists Xcode Cloud, perf-metrics and similar resources. Builds and uploads are not on that list.
  - Gotcha: asc-ipa-uploader uses `iat = now-30, exp = now+1200`, which is a lifetime of 1230 s and over the limit. Use `iat = now`, `exp = now + 19*60` and re-mint before expiry. Apple says reusing a token until it expires is fine and recommended.
- **`scope`:** each entry is a GET request plus a path and optional query string, e.g. `"GET /v1/apps?filter[platform]=IOS"`. ASC ignores `limit`, `cursor` and `sort` when matching. The doc only describes the HTTP `GET` method in scope entries, so **upload, PATCH and POST tokens should be minted without `scope`**. Treat scoping as an optimisation for read-only polling tokens only.
- **Signature encoding:** standard JWS ES256 (RFC 7518 §3.4): raw 64-byte `R||S`, not DER. Apple's doc only points to jwt.io. In Rust, `p256` + `ecdsa` produce a fixed-size `Signature`; the `.p8` key is PKCS#8 PEM.
- **Request header:** `Authorization: Bearer <jwt>`. The presigned upload URLs do **not** take a JWT (see §2.4).
- **Secrets policy for macbox:** read the key ID, issuer ID and `.p8` path or contents from env vars or files at runtime. Never log the JWT. Redact `Authorization` and the presigned URL query strings: the URLs carry `Signature=` and `AWSAccessKeyId=` [ANALOG uploading-assets example].
- **Required role:** ASC Help lists "Account Holder, Admin, App Manager, or Developer" for uploading builds ([DOC upload-builds help]). xtool PR docs say "App Manager (or Admin)" ([3P] xtool `Documentation/xtool.docc/Upload.md:12`). The minimum role that can call `POST /v1/buildUploads`, TestFlight group changes and review submissions is **[UNKNOWN]**. Assume App Manager and report 403 clearly.

## 2. Build upload flow (buildUploads / buildUploadFiles)

Base URL: `https://api.appstoreconnect.apple.com/` [SPEC `#/servers/0/url`]. Request bodies use `Content-Type: application/json`; a 415 means it was wrong ([DOC about-the-http-status-code]).

Availability: "You can now use Build uploads to upload and manage build uploads for your apps." [DOC 4.1 release notes]. The endpoints are tagged "App Store Connect API: 4.1.0 -" (e.g. https://developer.apple.com/documentation/appstoreconnectapi/post-v1-builduploads.md). Before 4.1 the path returned `404 PATH_ERROR` ([3P] https://developer.apple.com/forums/thread/788394).

### Endpoints [SPEC `#/paths`]

| Method | Path | operationId | Success |
|---|---|---|---|
| POST | `/v1/buildUploads` | buildUploads_createInstance | 201 `BuildUploadResponse` |
| GET | `/v1/buildUploads/{id}` (`include=build,assetFile,assetDescriptionFile,assetSpiFile`; `fields[...]`) | buildUploads_getInstance | 200 |
| DELETE | `/v1/buildUploads/{id}` | — | 204 |
| GET | `/v1/apps/{id}/buildUploads` (filters `cfBundleShortVersionString`, `cfBundleVersion`, `platform`, `state`; sort `±cfBundleVersion`, `±uploadedDate`) | — | 200 |
| GET | `/v1/buildUploads/{id}/buildUploadFiles`, `/relationships/buildUploadFiles` | — | 200 |
| POST | `/v1/buildUploadFiles` | buildUploadFiles_createInstance | 201 `BuildUploadFileResponse` |
| GET | `/v1/buildUploadFiles/{id}` | — | 200 |
| PATCH | `/v1/buildUploadFiles/{id}` (commit) | buildUploadFiles_updateInstance | 200 |

Errors declared on the POST and PATCH calls: 400, 401, 403, 404 (GET and PATCH), 409, 422 and **429** [SPEC `#/paths/~1v1~1buildUploads/post/responses`].

### 2.1 Create the BuildUpload

```http
POST /v1/buildUploads
{
  "data": {
    "type": "buildUploads",
    "attributes": {
      "cfBundleShortVersionString": "1.2.0",
      "cfBundleVersion": "42",
      "platform": "IOS"
    },
    "relationships": { "app": { "data": { "type": "apps", "id": "<ASC app id>" } } }
  }
}
```

- All three attributes and `relationships.app` are required [SPEC `#/components/schemas/BuildUploadCreateRequest`].
- `Platform` is one of `IOS | MAC_OS | TV_OS | VISION_OS` [SPEC `#/components/schemas/Platform`].
- Get the app ID from `GET /v1/apps?filter[bundleId]=<id>` [SPEC `/v1/apps` get params]. The app record must already exist. The API cannot create it ([3P] xtool `Upload.md:13`; the spec has no `POST /v1/apps`: `/v1/apps` only has `get`).
- The values must match the `.ipa`'s Info.plist. Read them from the IPA; don't take them from the user.

Response `BuildUpload` [SPEC `#/components/schemas/BuildUpload`]:
- `attributes`: `cfBundleShortVersionString`, `cfBundleVersion`, `createdDate`, `uploadedDate`, `platform`, and `state: {state: BuildUploadState, errors: [StateDetail], warnings: [StateDetail], infos: [StateDetail]}`.
- `StateDetail` is `{code, description}` [SPEC `#/components/schemas/StateDetail`].
- `BuildUploadState` is one of `AWAITING_UPLOAD | PROCESSING | FAILED | COMPLETE` [SPEC `#/components/schemas/BuildUploadState`].
- `relationships`: `build` (→ `builds`), `assetFile`, `assetDescriptionFile`, `assetSpiFile` (→ `buildUploadFiles`), and a `buildUploadFiles` link.

### 2.2 Reserve the file

```http
POST /v1/buildUploadFiles
{
  "data": {
    "type": "buildUploadFiles",
    "attributes": {
      "assetType": "ASSET",
      "fileName": "MyApp.ipa",
      "fileSize": 12345678,
      "uti": "com.apple.ipa"
    },
    "relationships": { "buildUpload": { "data": { "type": "buildUploads", "id": "<buildUpload id>" } } }
  }
}
```

Required: `assetType`, `fileName`, `fileSize` (int64, ≥1) and `uti` [SPEC `#/components/schemas/BuildUploadFileCreateRequest`].

- **`assetType`:** `ASSET | ASSET_DESCRIPTION | ASSET_SPI`.
- **`uti`:** `com.apple.ipa | com.apple.pkg | com.apple.binary-property-list | com.apple.xml-property-list | com.pkware.zip-archive`.

**What ASSET_DESCRIPTION and ASSET_SPI are:** Apple does not document them. The resource pages have no field descriptions (https://developer.apple.com/tutorials/data/documentation/appstoreconnectapi/builduploadfilecreaterequest/data-data.dictionary/attributes-data.dictionary.json). The plist UTIs fit `ASSET_DESCRIPTION` being the same `AppStoreInfo.plist` asset description that Transporter sends (§6). `ASSET_SPI` is probably a symbol or private-API analysis archive; that is a guess. **[UNKNOWN]**
- xtool PR #327 sends only one `ASSET` (`com.apple.ipa`) ([3P] `Sources/XKit/AppStoreConnect/BuildUploader.swift`, around the reservation call at file lines 230-237). Its author reports "about fifteen uploads of a production app", with accepted builds reaching VALID in about 2 min, and says the description and analyzer files Apple's own tool sends "turned out not to be required" ([3P] PR conversation).
- asc-ipa-uploader does the same (`asc-ipa-uploader.mjs:150-155`).
- Neither is Apple-confirmed. **Whether skipping ASSET_DESCRIPTION changes how the build is treated (e.g. App Store thinning or size reports) is [UNKNOWN].** For the "indistinguishable from Xcode" goal, this is the biggest open question on the upload side.

Response `BuildUploadFile.attributes` [SPEC `#/components/schemas/BuildUploadFile`]:
- `assetDeliveryState: {state: AWAITING_UPLOAD|UPLOAD_COMPLETE|COMPLETE|FAILED, errors, warnings}` [SPEC `#/components/schemas/AppMediaAssetState`]
- `assetToken`, `assetType`, `fileName`, `fileSize`, `uti`
- `sourceFileChecksums: Checksums`
- **`uploadOperations: [DeliveryFileUploadOperation]`**

`DeliveryFileUploadOperation` [SPEC `#/components/schemas/DeliveryFileUploadOperation`]:
`{ method: string, url: string, length: int64 ≥1, offset: int64 ≥0, requestHeaders: [{name, value}], expiration: date-time, partNumber: int64 ≥1, entityTag: string }`

### 2.3 Upload the parts

For each operation, send `method` (in practice `PUT`) to `url` with exactly the `requestHeaders` given. The body is bytes `[offset, offset+length)` of the file.

[ANALOG uploading-assets-to-app-store-connect] (written for screenshots, not builds):
- "The provided upload URLs are unauthenticated and time-limited. You don't need to supply a JWT; don't share the URLs."
- "You can upload parts of your asset concurrently and in any order." A failed part can be resent any time before commit.
- "plan to finish an upload within a week of creating the asset reservation". The per-URL expiry is the `Expires` query parameter. For builds, the spec also has an explicit `expiration` field.

Build-specific practice [3P xtool PR #327 `BuildUploader.swift`]:
- Up to 4 parts in parallel (`maxConcurrentParts = 4`, file line ~25).
- If a part's `expiration` is within 60 s, re-`GET /v1/buildUploadFiles/{id}` and pick the operation with the same `offset`/`length` (file lines ~317-328).
- The PR author reports parts of about 5 MiB. The part size is **chosen by Apple**: always follow the operations, never your own chunking.
- **`entityTag`:** `entityTag` and `partNumber` suggest an S3-style multipart upload. Whether the client must send each part's response `ETag` back on commit is **[UNKNOWN]**: `BuildUploadFileUpdateRequest` has no field for it (§2.4), so probably not.
- **Presigned host(s):** the analog example shows `store-NNN.blobstore.apple.com`. The real hosts for build uploads are **[UNKNOWN]**. A sandbox allowlist must take them from the reservation response at runtime, not hard-code them.

### 2.4 Commit

```http
PATCH /v1/buildUploadFiles/{id}
{ "data": { "type": "buildUploadFiles", "id": "<file id>",
            "attributes": { "uploaded": true,
                            "sourceFileChecksums": { "file": { "hash": "<hex?>", "algorithm": "SHA_256" } } } } }
```

- Attributes are `uploaded` (nullable bool) and `sourceFileChecksums` (nullable `Checksums`) [SPEC `#/components/schemas/BuildUploadFileUpdateRequest`].
- `Checksums = { file: {hash, algorithm: MD5|SHA_256}, composite: {hash, algorithm: MD5} }` [SPEC `#/components/schemas/Checksums`, `#/components/schemas/ChecksumAlgorithm`].
- **Are checksums optional?** The 4.1 note "Checksums are not required for upload" is about **asset packs** [DOC 4.1 release notes]. For builds, both xtool and asc-ipa-uploader commit only `{"uploaded": true}` and report success [3P].
- **Hash encoding** (hex or base64) and **how "composite" is computed** are **[UNKNOWN]**. The analog screenshot doc uses a lowercase-hex MD5 under a different, deprecated field `sourceFileChecksum` [ANALOG].
- **Recommendation:** send `file` as SHA_256 only behind a flag that a live run has checked. Default to `uploaded: true` alone, which is the documented-optional path.
- **Commit idempotency:** xtool handles an ambiguous network failure by GETting the file state. `UPLOAD_COMPLETE`/`COMPLETE` means done; `AWAITING_UPLOAD` means patch again ("Committing twice is harmless") ([3P] `BuildUploader.swift` ~340-361).
- Per the analog doc, ASC checks that the bytes received equal `fileSize`, otherwise the commit fails. After commit no more parts are accepted [ANALOG].
- WWDC25: "send a PATCH request with the uploaded property true. If successful, you will get 200 OK responses with the state COMPLETE." This is the *file* delivery state, not build validity (see §3).

### 2.5 Duplicate and invalid uploads

- The build number must be higher than previous uploads of the same version ([3P] xtool `Upload.md:23`; Apple's ASC Help says "The build string is used to uniquely identify the build throughout the system").
- **Which call rejects a duplicate** (409 on `POST /v1/buildUploads`, or `FAILED` later with a `StateDetail`) is **[UNKNOWN]**.
- Pre-check with `GET /v1/apps/{id}/buildUploads?filter[cfBundleVersion]=42&filter[cfBundleShortVersionString]=1.2.0` and/or `GET /v1/builds?filter[app]=<id>&filter[version]=42` [SPEC filters]. asc-ipa-uploader uses the second ([3P] `asc-ipa-uploader.mjs:131`; it treats `Build.version` as `CFBundleVersion`).
- Validation errors appear as `StateDetail` with ITMS-style codes. Example from PR #327: `90034: Missing or invalid signature`, about 5 min after commit [3P].

## 3. Three separate state machines: poll in this order

| # | Resource / field | Values | Meaning |
|---|---|---|---|
| A | `BuildUploadFile.attributes.assetDeliveryState.state` | AWAITING_UPLOAD → UPLOAD_COMPLETE → COMPLETE / FAILED | Bytes received [SPEC `AppMediaAssetState`] |
| B | `BuildUpload.attributes.state.state` (+`errors`/`warnings`/`infos`) | AWAITING_UPLOAD → PROCESSING → COMPLETE / FAILED | Apple's ingestion and validation of the binary [SPEC `BuildUpload`] |
| C | `Build.attributes.processingState` | PROCESSING → VALID / INVALID / FAILED | The build record used for TestFlight and review [SPEC `#/components/schemas/Build/properties/attributes/properties/processingState`] |

Plan:
1. After commit, poll **B** with `GET /v1/buildUploads/{id}?include=build`. On `FAILED`, report every `errors[].code: description` and stop. xtool PR #327 polls B, starting at 5 s and growing ×1.5 to a 30 s cap, with a 30 min timeout ([3P] `BuildUploader.swift` ~20-25, 391-426).
2. Once `relationships.build.data.id` is present, poll **C** with `GET /v1/builds/{buildId}` until `VALID`.
3. Do not poll only `/v1/builds` the way asc-ipa-uploader does: that misses the upload's own validation errors.

Alternative to polling: webhook event `BUILD_UPLOAD_STATE_UPDATED`. Payload: `{"data":{"type":"buildUploadStateUpdated","attributes":{"newState":"COMPLETE"},"relationships":{"instance":{"data":{"type":"buildUploads","id":…}}}}}`, signed with HMAC-SHA256 in `X-Apple-SIGNATURE` (https://developer.apple.com/documentation/appstoreconnectapi/webhook-events; WWDC25 324). This needs a public HTTPS receiver, so it is optional for a sandbox CLI.

TestFlight side: `BuildBetaDetail` has `internalBuildState` (`InternalBetaState`: PROCESSING, PROCESSING_EXCEPTION, MISSING_EXPORT_COMPLIANCE, READY_FOR_BETA_TESTING, IN_BETA_TESTING, EXPIRED, IN_EXPORT_COMPLIANCE_REVIEW) and `externalBuildState` (`ExternalBetaState`: the same plus READY_FOR_BETA_SUBMISSION, WAITING_FOR_BETA_REVIEW, IN_BETA_REVIEW, BETA_REJECTED, BETA_APPROVED, NOT_APPLICABLE) [SPEC `#/components/schemas/InternalBetaState`, `ExternalBetaState`]. Read it with `GET /v1/builds/{id}?include=buildBetaDetail` or `GET /v1/buildBetaDetails/{id}`.

Rate limit: 3600 requests per hour per key is typical (§7). A 15 s poll for 30 min is about 120 calls, which is fine.

## 4. Export compliance

Use one of two routes (they combine):

1. **In the binary (preferred: identical to what Xcode users do):** put `ITSAppUsesNonExemptEncryption = NO` (or `YES` plus `ITSEncryptionExportComplianceCode`) in Info.plist. "If you don't have the ITSAppUsesNonExemptEncryption key… App Store Connect walks you through an export compliance questionnaire every time you upload" (https://developer.apple.com/documentation/bundleresources/information-property-list/itsappusesnonexemptencryption; https://developer.apple.com/documentation/security/complying-with-encryption-export-regulations). macbox should decide this **before signing**, since changing Info.plist afterwards breaks the signature.
2. **Through the API after processing:** `PATCH /v1/builds/{id}` with `{"data":{"type":"builds","id":"…","attributes":{"usesNonExemptEncryption":false}}}`. The attributes are `expired` and `usesNonExemptEncryption`, both nullable bools; the `appEncryptionDeclaration` relationship is optional [SPEC `#/components/schemas/BuildUpdateRequest`]. Returns 200 `BuildResponse`.
   - For non-exempt encryption: `POST /v1/appEncryptionDeclarations` (required `appDescription`, `containsProprietaryCryptography`, `containsThirdPartyCryptography`, `availableOnFrenchStore`) [SPEC `#/components/schemas/AppEncryptionDeclarationCreateRequest`], then link it with `PATCH /v1/builds/{id}/relationships/appEncryptionDeclaration`.
   - Until compliance is answered, the build shows `MISSING_EXPORT_COMPLIANCE` in `BuildBetaDetail` and the version shows `WAITING_FOR_EXPORT_COMPLIANCE` [SPEC enums].

## 5. TestFlight distribution

- **List groups:** `GET /v1/apps/{appId}/betaGroups` or `GET /v1/betaGroups?filter[app]=<id>&filter[name]=<n>` [SPEC]. `BetaGroup` attributes include `name`, `isInternalGroup`, `hasAccessToAllBuilds`, `publicLinkEnabled`, `feedbackEnabled` and others [SPEC `#/components/schemas/BetaGroup`]. Internal groups with `hasAccessToAllBuilds=true` get every VALID build automatically, so there is nothing to add.
- **Add a build to groups** (either direction):
  - `POST /v1/builds/{buildId}/relationships/betaGroups` with `{"data":[{"type":"betaGroups","id":"…"}]}` → **204** [SPEC `BuildBetaGroupsLinkagesRequest`]
  - `POST /v1/betaGroups/{groupId}/relationships/builds` with `{"data":[{"type":"builds","id":"…"}]}` → **204** [SPEC `BetaGroupBuildsLinkagesRequest`]
- **"What to Test" text:** `POST /v1/betaBuildLocalizations` with `{"data":{"type":"betaBuildLocalizations","attributes":{"locale":"en-US","whatsNew":"…"},"relationships":{"build":{"data":{"type":"builds","id":"…"}}}}}` [SPEC `BetaBuildLocalizationCreateRequest`].
- **External testing → Beta App Review:**
  - Submit with `POST /v1/betaAppReviewSubmissions` and `{"data":{"type":"betaAppReviewSubmissions","relationships":{"build":{"data":{"type":"builds","id":"…"}}}}}` → 201 [SPEC `BetaAppReviewSubmissionCreateRequest`]. `betaReviewState` is one of WAITING_FOR_REVIEW, IN_REVIEW, REJECTED, APPROVED [SPEC `BetaReviewState`].
  - Contact and demo account details come from `betaAppReviewDetails` (`contactEmail`, `demoAccountRequired`, `notes`, …; `PATCH /v1/betaAppReviewDetails/{id}`) [SPEC `BetaAppReviewDetail`].
  - Whether every build needs its own submission, or only the first of a version, is **[UNKNOWN]**. Read `externalBuildState`: `READY_FOR_BETA_SUBMISSION` means submit.
- **Optional:** `PATCH /v1/buildBetaDetails/{id}` with `autoNotifyEnabled` [SPEC `BuildBetaDetailUpdateRequest`].

## 6. App Store submission (App Review)

1. **Find or create the version:**
   - Find: `GET /v1/apps/{appId}/appStoreVersions?filter[versionString]=1.2.0&filter[platform]=IOS` (also `filter[appStoreState]`, `filter[appVersionState]`) [SPEC].
   - Create: `POST /v1/appStoreVersions` with `attributes {platform, versionString, copyright?, releaseType? MANUAL|AFTER_APPROVAL|SCHEDULED, earliestReleaseDate?, reviewType? APP_STORE|NOTARIZATION}` and `relationships.app` (required; `build` optional) → 201 [SPEC `AppStoreVersionCreateRequest`].
2. **Attach the build:** `PATCH /v1/appStoreVersions/{versionId}/relationships/build` with `{"data":{"type":"builds","id":"…"}}` → **204** [SPEC `AppStoreVersionBuildLinkageRequest`].
3. **Metadata prerequisites:** localizations (`description`, `keywords`, `supportUrl`, `whatsNew`, … via `/v1/appStoreVersionLocalizations`) [SPEC `AppStoreVersionLocalization`], screenshots (now the App Asset Library [ANALOG uploading-assets note]), age rating, pricing and App Privacy. The **full set ASC requires before `submitted:true` succeeds is [UNKNOWN] here.** Expect a 409 or 422 `ErrorResponse` that lists what is missing, and show it to the user verbatim.
4. **Review submission** (the current API; `appStoreVersionSubmissions` is gone from spec 4.6.1, as `/v1/appStoreVersionSubmissions` is absent from `#/paths`):
   - a. `POST /v1/reviewSubmissions` with `{"data":{"type":"reviewSubmissions","attributes":{"platform":"IOS"},"relationships":{"app":{"data":{"type":"apps","id":"…"}}}}}` → 201. Since 4.1 `platform` is optional on create [DOC 4.1 notes; SPEC `ReviewSubmissionCreateRequest`].
     - Reuse an open one first: `GET /v1/reviewSubmissions?filter[app]=<id>&filter[state]=READY_FOR_REVIEW`.
   - b. `POST /v1/reviewSubmissionItems` with `{"data":{"type":"reviewSubmissionItems","relationships":{"reviewSubmission":{"data":{"type":"reviewSubmissions","id":"…"}},"appStoreVersion":{"data":{"type":"appStoreVersions","id":"…"}}}}}` → 201. Only `reviewSubmission` is required; the item relationship can also be an in-app purchase, a custom product page, and so on [SPEC `ReviewSubmissionItemCreateRequest`].
   - c. `PATCH /v1/reviewSubmissions/{id}` with `{"data":{"type":"reviewSubmissions","id":"…","attributes":{"submitted":true}}}` → 200. Cancel with `{"canceled":true}` [SPEC `ReviewSubmissionUpdateRequest`].
   - d. Poll `ReviewSubmission.state`: READY_FOR_REVIEW, WAITING_FOR_REVIEW, IN_REVIEW, UNRESOLVED_ISSUES, CANCELING, COMPLETING, COMPLETE [SPEC `ReviewSubmission.attributes.state`]. Version state is in `AppStoreVersion.appVersionState`/`appStoreState` (e.g. `WAITING_FOR_REVIEW`, `REJECTED`, `PENDING_DEVELOPER_RELEASE`) [SPEC `AppStoreVersionState`].

## 7. Rate limits and errors

- Every response carries `X-Rate-Limit: user-hour-lim:3500;user-hour-rem:500;`, a **rolling hour per API key**. "Actual limits can vary." Going over returns **429 `RATE_LIMIT_EXCEEDED`** [DOC identifying-rate-limits]. Parse the header. Back off when `user-hour-rem` is low or on a 429. 429 is declared on every endpoint used here [SPEC].
- Error body `ErrorResponse = {errors:[{id, status, code, title, detail, source?: {pointer}|{parameter}, links?, meta?}]}`; `code`, `detail`, `status` and `title` are required [SPEC `#/components/schemas/ErrorResponse`].
- Status meanings: 400 invalid; 401; 403 (key revoked, badly formatted token, or operation not allowed); 404; 409 (conflicts with API rules); 415 (Content-Type not JSON); 422; 429; 500 [DOC about-the-http-status-code].
- **Practice** [3P asc-ipa-uploader `api()` retry loop]: a newly created key can return 401 briefly. Retry a 401 a few times with a delay, then fail. Retry network errors and 5xx with backoff. Never retry 4xx other than 401 (new key) and 429.

## 8. Transporter (iTMSTransporter) on Linux: why it is not a fallback

[DOC Transporter User Guide 4.3]
- **Supported:** macOS, Windows, and **Red Hat Enterprise Linux (64-bit)**. Installer `iTMSTransporter_installer_linux_4.2.0.<build>.sh` → `/usr/local/itms`; `-m downloadInstaller -os Linux -arch x86_64|arm64|aarch64`.
- **Upload:** `iTMSTransporter -m upload -assetFile MyApp.ipa -assetDescription AppStoreInfo.plist (-apiKey <KEYID> -apiIssuer <ISSUER> | -jwt <JWT>) [-v eXtreme]`.
  - `-f` cannot be used for apps.
  - With `-apiKey`, the key must be named `AuthKey_<KEYID>.p8` in `./private_keys`, `~/private_keys`, `~/.private_keys` or `~/.appstoreconnect/private_keys`.
  - `-u`, `-p` and `-asc_provider` are not allowed with `-apiKey`/`-apiIssuer` or `-jwt`.
- **Blocker:** "`-assetDescription` … is required for Linux and Windows App uploads." It is the `AppStoreInfo.plist`, and that file "is only present if you export the archive using the `xcodebuild` command" with `generateAppStoreInformation = YES` in ExportOptions.plist [DOC Xcode Help "Archive export files"]. There is no Apple-documented way to make it without Xcode on a Mac. → The **REST `buildUploads` API is the only documented, Mac-free path.** `altool` and the Transporter app are macOS-only [DOC upload-builds help].

## 9. Implications for "indistinguishable from an Xcode-built upload"

These are outside the upload API itself, but they decide acceptance:
- **SDK/Xcode gate:** ASC Help says iOS apps must be "Built using Xcode 26 or later" [DOC upload-builds help table]; see also https://developer.apple.com/news/upcoming-requirements/.
  - **How ASC detects the Xcode version is [UNKNOWN] from Apple docs.**
  - xtool PR #327's inspector warns when Info.plist lacks `DTXcode`, `DTXcodeBuild`, `DTSDKBuild`, `DTPlatformName`, …, because "Apple may reject such a build with 'Unsupported SDK or Xcode version'" ([3P] `Documentation/xtool.docc/Upload.md:35`; key list in `Sources/XKit/AppStoreConnect/IPAInspector.swift` ~line 61). Its test fixture uses `"DTXcode": "2650"`.
  - → macbox-build must emit the full set of DT* keys with values that match the SDK actually used (taken from the user's Xcode.xip `SDKSettings.plist` and the Xcode `version.plist`). `crates/macbox-build/src/bundle.rs:51-60` currently writes only CF*/LS* keys, and that is the macOS path. Where the iOS Info.plist comes from (xtool's planner) still needs checking.
- **Icons:** the build needs `Assets.car` + `CFBundleIconName` ([3P] xtool inspector `Upload.md:32`; Apple forum thread/92638 cited in the task).
- **Signing:** use an App Store distribution provisioning profile with no `get-task-allow`. "A build from `xtool dev build` is signed for development, so it fails" ([3P] `Upload.md:41`).
- **Asset description and SPI files:** Xcode's uploader probably sends extra files (`ASSET_DESCRIPTION`, `ASSET_SPI`) that a Linux client cannot produce today. Reported uploads succeed without them [3P]. Whether their absence has any downstream effect is [UNKNOWN] and needs a live A/B check (same app; Xcode upload versus API upload; compare `BuildUpload.state.warnings/infos` and the TestFlight build metadata).

## 10. Proposed macbox-publish design (for the implementer)

- `asc::jwt`: ES256 via `p256` and `ecdsa`. Use 19 min tokens with auto re-mint, no `scope` on mutating calls, and support both team (`iss`) and individual (`sub:"user"`) keys. Credentials come from `MACBOX_ASC_KEY_ID`, `MACBOX_ASC_ISSUER_ID`, and `MACBOX_ASC_KEY_PATH` or `MACBOX_ASC_KEY_P8`; these names are a proposal.
- `asc::client`: a JSON:API client over `api.appstoreconnect.apple.com`. Parse `X-Rate-Limit`, map `ErrorResponse` into `macbox_core::Error::Protocol`, redact secrets.
- `asc::upload`:
  1. Read the version, build number and bundle ID from the IPA.
  2. Pre-flight checks: DT* keys, Assets.car, distribution profile, `ITSAppUsesNonExemptEncryption`.
  3. Resolve the app ID, then pre-check for a duplicate build number.
  4. `POST buildUploads`, then `POST buildUploadFiles`.
  5. Upload parts with ≤4 in parallel, honouring each part's `expiration` and refreshing it when needed.
  6. Commit idempotently.
  7. Poll B, then C.
- `asc::testflight`: export compliance PATCH, beta group linkage, whatsNew, optional beta review submission.
- `asc::review`: version find/create, build linkage, reviewSubmissions create, item, submit, poll.
- **Verification plan (nothing above was live-tested):**
  1. **Offline:** generate request and response fixtures from `openapi.oas.json` and run a mock server (e.g. `wiremock` or a hand-rolled axum stub). Test chunk math (offset and length coverage equal to `fileSize`, no gaps), expiry refresh, commit retry, state polling with FAILED+errors, and 429 backoff.
  2. **JWT:** check against a known ES256 vector (`jsonwebtoken` or `p256` round-trip). Assert `exp - iat ≤ 1200`.
  3. **Live, manual, user-run with their own key:**
     - (a) Upload a known-good Xcode-built IPA through the API. This proves the client.
     - (b) Upload a macbox-built IPA and record `BuildUpload.state.{errors,warnings,infos}` and the `Build.processingState`.
     - (c) Probe once each: a duplicate build number (which call fails and with what code), `sourceFileChecksums` SHA_256 hex versus base64, and the presigned hostnames for the sandbox allowlist.

## Unknowns (summary)

1. What `ASSET_DESCRIPTION` and `ASSET_SPI` contain, and whether leaving them out changes anything after upload.
2. `Checksums` hash encoding and the composite algorithm, and whether build commits need checksums.
3. Whether `entityTag` must be echoed back.
4. The presigned upload hostnames.
5. Which call returns the duplicate-build-number error, and its code.
6. The minimum API key role for each step.
7. How ASC decides "built with Xcode 26 / iOS 26 SDK" (assumed: Info.plist DT* keys plus Mach-O `LC_BUILD_VERSION` SDK; unverified).
8. The complete metadata ASC requires before a review submission can be submitted.
9. Whether external TestFlight needs a Beta App Review submission for every build.
