# crates.io delivery

The public renderer family is `tilewright-scene`, `tilewright-render-resources`,
`tilewright-render-api`, `tilewright-render-ui`, `tilewright-render-world`,
`tilewright-render-testkit`, `tilewright-render-wgpu`, and
`tilewright-render-sdl3`. The policy allowlist in
`policy/crate-release.json` is authoritative. `tilewright-render` stays a GitHub
application artifact and has `publish = false`.

Only source releases from `main` may own registry coordinates. Maintenance
branches still prepare and verify the complete package graph, then omit the
selected crate archives and emit an empty publication manifest. Their source
and application releases continue independently without reserving Cargo
versions for the main-only publisher.

Cargo packages share the workspace version, initially `0.1.0`. This version is
independent of the semantic-release source tag. Change the workspace version and
all exact internal dependency requirements together whenever packaged content
changes after publication. Required validation compares packaged content with
the accepted base and rejects changed content at an unchanged published version.
A change to a crate's directory, the root `Cargo.toml`, `.cargo/`, the
toolchain or the policy path counts as changed content for the crates it
affects. A change to `Cargo.lock` alone does not: see [the embedded
lockfile](#the-embedded-cargolock).

Bump the version with one command:

```sh
python3 tools/crate_prepare.py bump --to X.Y.Z
```

It moves, as one reviewed set:

- `Cargo.toml`: the workspace `version` and the eight exact
  `tilewright-*` internal dependency requirements;
- `Cargo.lock`, refreshed with `cargo update --workspace --offline`;
- `deny.toml`: the `tilewright-render-ui@VERSION` licence exception. cargo-deny
  keeps the exact version on purpose, so the exception never covers a registry
  copy of the name. Until it moves, `cargo deny` fails with "unmatched license
  exception" and rejects the crate's OFL-1.1 licence.

It refuses a version that does not move forward and stops before writing if any
of these copies is missing. If `cargo update` fails, it restores `Cargo.toml`
and `deny.toml` and prints Cargo's error. Nothing else names the crate version:
`policy/dependencies.json` grants the OFL-1.1 exception to the
`tilewright-render-ui` workspace member at the workspace version
(`"version": "workspace"`, which `tools/check-dependencies.sh` matches only for
a path package with no source), and `tools/test-check-dependencies.sh` injects
the workspace version into its mock metadata. A failed `check-version` prints
the bump command with the next patch version; use a minor bump for a public API
break. `python3 tools/crate_prepare.py check-version --base <base commit>`
confirms the bump.

### The embedded Cargo.lock

Since Cargo 1.84 every packaged library carries a `Cargo.lock`. Cargo ignores a
dependency's lockfile, so for a library it is release evidence, not content.
The owner decided on 2026-12-06 that a lockfile-only change, such as a
dependency update with no manifest change, needs no crate version bump:

- `check-version` ignores `Cargo.lock` unless a policy crate has a `bin`
  target;
- when preparation reuses a published coordinate, it compares the inventory and
  every file except `Cargo.lock` and `.cargo_vcs_info.json`. A crate with a
  declared `bin` target, `src/main.rs` or `src/bin/` keeps `Cargo.lock` in the
  comparison. Examples do not count, by design: `tilewright-render-testkit` and
  `tilewright-render-wgpu` ship dev and performance examples, and
  `cargo install CRATE --example NAME --locked` would read the packaged
  lockfile, but counting them would bring back a bump of the whole family for
  every lockfile change. The guard therefore does not cover every consumer of
  the embedded lockfile;
- `tools/verify-packages.sh` verifies each extracted crate against the
  workspace `Cargo.lock` of the revision being released, not the one embedded
  in the archive, because a reused archive can pin versions absent from the
  offline cache.

The trade-off: a reused archive keeps the `Cargo.lock` of the release that
first published it, which can be older than `main`'s. cargo-deny, Trivy, Syft
and `tools/check-dependencies.sh` still check the workspace lockfile on every
pull request, on `main` and in each release, and the CLI and browser package
build from it. Reused archives are never rebuilt or replaced, and the
attestation is unchanged.

For already published coordinates, preparation packages each candidate separately
against the production registry twice. It compares the complete inventory and
canonical contents with the original owning archive; only the candidate's VCS
revision and, for a library, its embedded `Cargo.lock` are excluded from that
content comparison. Reuse always stages the original archive's exact bytes.
The original archive must match its owning source provenance and the registry
API, index and downloaded bytes before reuse. Missing, conflicting or unresolved
registry state stops preparation.

The standalone graph verifier receives those exact original archives alongside
twice-reproduced new packages. Only new coordinates enter Cargo's packaging
overlay, so a source-only commit cannot replace published dependency checksums
with checksums of regenerated archives. Existing coordinates remain owned by
the original release and are omitted from the new manifest and assets. A genuine
content change at an existing version still requires a version bump.
Explicit `--source-package NAME` selections require `publish = false`; they join
the new package graph for verification and remain source assets without registry
ownership. Maintenance and offline validation continue to verify their complete
current graph without consulting main's coordinate ownership.

`tools/crate_prepare.py` runs without registry credentials. It prepares the
allowlisted Cargo archives, checks their normalized manifests and dependency
order, verifies standalone packages, and writes `crate-release.json` with the
source revision, source tag, package inventory and exact SHA-256 checksums.
The source release attaches each newly owned package archive, this manifest,
source provenance and checksums before dispatching the publisher. The manifest selects only new
crate versions; unchanged versions retain their original owning release. Preserve the CLI, corpus, SBOM,
browser package tarball and source archive assets in that release. The browser package tarball
(`seraphinastudios-tilewright-render-X.Y.Z.tgz`, see [the browser package](WEB.md#release-asset)) takes the
source release version, never a crate version, and has its own provenance statement; the crate manifest's
attestation is unchanged.

`publish-crate.yml` runs from protected `main`. Its `automatic` dispatch accepts
the exact source release ID, full source revision and manifest digest. The
publisher checks release/tag/repository identity, verifies every asset and
normalized dependency record, exchanges GitHub OIDC in `crates-io-release`, and
uploads the stored archives directly to crates.io. It runs no Cargo build or
package hook. Source and application builds run first in a separate read-only
job without publication credentials. The native half of the release
revalidation (`tools/validate.sh native`) runs before it in its own job,
`Revalidate native release revision`, which the preparing job needs. For
pushes and dispatches on `main` that job runs on the studio's own runners. It
produces no release bytes and holds no credentials, and those runners admit
only selected workflows on `refs/heads/main`, this one included. The preparing
and attesting jobs always run on GitHub-hosted runners; publication checks the
attesting job's runner through its certificate. If the studio's runners are
down, set the repository or organization variable `STUDIO_RUNNERS` to `off`,
cancel the waiting run and dispatch the workflow again on `main`: the new run
uses GitHub-hosted runners. After a native revalidation failure, "Re-run
failed jobs" also reruns the preparing job, which never ran, in the same
attempt.
The source-release finalizer verifies the prepared revision, source version
and checksums before creating a tag. Dependencies must become visible with matching
checksums in the sparse index before dependent uploads proceed. Existing exact
packages are idempotent; a conflicting checksum stops publication. Hourly
reconciliation revisits eligible releases to recover interrupted dispatches or
index propagation delays.

In that read-only job, source version planning and crate preparation read the
release catalog through the GitHub API with the job's Actions token as
`GH_READ_TOKEN`. Unauthenticated API reads share 60 requests per hour per runner
address, and an exhausted address fails the release. The helper sends the token
only to `api.github.com`, never to release downloads or crates.io.
`tools/package-release.sh` passes it to `crate_prepare.py` alone, which strips
it from Cargo, so builds, packers and scanners never see it.

### cargo-deny in validation

`tools/validate.sh` runs `cargo deny --locked check advisories bans licenses
sources` with the pinned cargo-deny release that
`tools/install-ci-dependencies.sh` installs. It checks the whole locked graph
for all targets and features. The checks cover security advisories at every
severity, unmaintained and unsound advisories (cargo-deny's defaults), yanked
crates, the licence allowlist and exception, the banned packages, and crates.io
as the only source. It fetches the RustSec advisory database each run.

A newly published advisory against a locked crate, or a failure to fetch the
database, therefore fails `Renderer validation` on every pull request, on
`main` and in the release run, without any change in this repository. Recovery:

- Prefer upgrading or replacing the affected crate.
- Otherwise add a reviewed entry to `[advisories] ignore` in `deny.toml` with
  the advisory ID, the reason it does not apply or cannot yet be fixed, and a
  review date, and remove it once a fixed version is locked. `deny.toml` is not
  packaged crate content, so this needs no crate version bump.
- Re-run a run that failed only to fetch the database.

A release run that fails validation creates no tag, release or publication.
The next successful release run on `main` releases those commits with its own
and prepares any crate version they bumped, as usual.

## Immutable source-release ownership

Repository governance enables immutable GitHub releases before activation. The
publisher and owner bootstrap inspect the public source release and require
`immutable: true` before any registry write. The source finalizer verifies the
prepared assets without querying administrator-only repository settings. If
immutable releases were misconfigured, a mutable source release can exist, but
its crate publication fails closed. Preserve that release and its evidence for
explicit owner review; do not automatically delete, rewrite or replace assets.

## Attested evidence and durable upload intent

A separate signer job verifies the complete prepared payload, then uses the
pinned official `actions/attest-build-provenance` action to attest the exact
`crate-release.json` bytes. It runs no Cargo or package hook and holds no release
write token. The source finalizer waits for this signer before creating the
source release.

Before publication, the helper retrieves bounded official attestation bundles,
including GitHub's compressed storage responses, without forwarding credentials
to storage. The preinstalled official GitHub CLI (2.68 or newer) verifies their
signatures in a fresh configuration without registry or GitHub write credentials.
Certificate checks bind the subject digest, repository ID, protected `main`,
source and workflow revisions, GitHub-hosted runner, and exact source workflow
run and attempt. In that producing attempt, the jobs that built and attested
the evidence (`Prepare renderer release without publication credentials` and
`Attest verified renderer source release manifest`) must have succeeded once
the attempt completes. The later `Release renderer` job only publishes the
release and dispatches the publisher, so its failure after publication does not
invalidate the evidence. Unrelated successful runs cannot authorize publication.

Before each registry PUT, the publisher atomically creates and reads back
`refs/tags/crate-upload-intent/NAME/VERSION`, recording the archive and manifest
digests, source release, revision and verified producer. A preexisting intent
blocks another automatic attempt even when public registry reads still report
absence. The publisher's contents-write permission serves this reservation;
`GH_INTENT_TOKEN` is exposed only to the upload step and is stripped before
Cargo or signature-verifier subprocesses. The precheck, source tree lookup and
post-creation readback use that same GitHub intent authority, refuse redirects
and request cache revalidation. Reads retry at most three times for transport
failures or HTTP 502/503/504; only the post-creation readback also retries HTTP
404 to allow propagation. Creation requests and registry PUTs are never retried.
An existing intent or a mismatched readback still stops publication.

After each automatic PUT, before registry confirmation, the helper logs and
writes a `tilewright-crate-put-outcome` JSON receipt. It records the source
release/revision, manifest/archive digests, intent ref/commit, verified producer,
publishing run/attempt and workflow revision, actual HTTP status when received,
and a fixed outcome category. The result is `acknowledged`, `rate_limited` (HTTP
429 only), or `uncertain`; a retry time is included only when strictly parsed
and normalized to UTC. Raw response bodies, header dumps, exception messages
and credentials are never recorded. Redirects are refused and their status is
retained. Transport failures retain a status if headers were already received.
The workflow collects receipts from its temporary directory as
`crate-put-outcomes-RUN_ID-ATTEMPT`, including when upload fails, with 90-day
retention. The receipt is diagnostic evidence, not proof of registry visibility
or permission to retry. Confirmation still uses registry reads only.

If receipt persistence fails after a PUT, the helper stops and retains the
intent as unresolved; a partial file or log cannot authorize recovery. Missing
receipts, including for older runs, say nothing about whether the registry
accepted a write. These diagnostics cannot recover a response discarded by
an older publisher.

Retain an intent after ambiguous upload results. The owner must establish whether
the registry accepted the write; public absence alone is insufficient. Only
explicit owner recovery after authoritative confirmation of no accepted write
may remove the reservation and authorize another attempt. A matching published
coordinate retains its reservation permanently. Bootstrap uses the same gate and
a separate authenticated owner GitHub session for the intent; the crate token
never reaches the GitHub CLI.

## Initial ownership and activation

All eight names require an owner-run initial crates.io publication with a
narrowly scoped local API token, using the verified source-release archives.
Configure each crate's GitHub trusted publisher on crates.io with repository
owner `seraphinastudios`, repository `tilewright-renderer`, workflow
`publish-crate.yml` and environment `crates-io-release`. Keep the token out of
GitHub Actions, logs and committed files. Repository code prepares this rollout;
merging a candidate does not itself grant registry ownership or configure a
trusted publisher. The coordinator must verify initial versions and exact
checksums before activating automatic publication.

For a local preparation, run the pinned credential-free build image and use an
isolated Cargo cache:

```sh
python3 tools/crate_prepare.py check-version --base ACCEPTED_BASE_SHA
python3 tools/crate_prepare.py prepare --source-tag vSOURCE_VERSION --output /tmp/renderer-crates
```

For owner-authorized recovery, first resolve any existing intent as described
above, then dispatch the existing eligible release through the same workflow
with its exact release ID, revision and manifest checksum. HTTP 403 and other
non-429 failures remain uncertain; a status alone does not authorize removing
an intent. Never rebuild or replace release archives to recover a failed upload. Correct conflicting
packages through a new reviewed Cargo version and source release.

### Owner bootstrap

`tools/crate_release.py bootstrap` performs the initial publication from the
owner's terminal, never from Actions. It needs:

- a clean checkout of `main` that includes the reviewed bootstrap tooling;
- GitHub CLI 2.68 or newer, signed in as the owner with push access to this
  repository. The tool refuses older versions: `gh attestation verify` checks
  the manifest attestation, and the owner session reserves the upload intents;
- a crates.io API token with the `publish-new` scope from the owner account,
  typed at the hidden prompt and never placed in the environment. Its expiry
  must outlast the paced run described below.

For the v1.14.0 source release:

```sh
python3 tools/crate_release.py bootstrap \
  --release-id 418808670 \
  --revision 8f02a371066e002357b29fed94fb16a926b3a977 \
  --manifest-sha256 fadd48beb920aeaa5cca5a1d4999f719e6a8858df813ee5bbe82c9fc4db20875 \
  --expected-owner zoeyrose \
  --expected-owner-id 437663 \
  --burst 5
```

`--expected-owner` and `--expected-owner-id` are the owner's crates.io login
and numeric user ID, as shown by `https://crates.io/api/v1/users/LOGIN`. The
tool verifies the release evidence, lists the absent crates and asks the owner
to type `PUBLISH AS zoeyrose` before it reads the GitHub session or the token.
Crates already published with matching checksums and ownership are skipped, so
a later run continues where an earlier one stopped.

### New-crate rate limit

crates.io lets an account publish 5 new crate names in a burst, then one more
every 10 minutes (`LimitedAction::PublishNew` in rust-lang/crates.io
`src/rate_limiter.rs`). A refused upload would strand the intent reserved for
it, so the bootstrap paces itself before each reservation. It uploads
the first `--burst` crates (default 5) at once. Before each further crate it
waits 610 seconds, one refill period plus a 10-second margin, and prints the
remaining time. With the default burst, eight new names take a little over
30 minutes.

A resumed run accounts for its own release: for each crate of this release
that is already published, the bootstrap reads its creation time from crates.io
and lowers the burst by those created in the last 50 minutes (five refill
periods plus the margin). An unreadable creation time counts as recent. The
bootstrap cannot see other new names this account published, for example
through another repository's bootstrap. Lower `--burst` for those yourself: use
5 minus that count, or `--burst 0` to wait before every upload. If `--burst` is
too high, crates.io refuses the upload with HTTP 429 and the run stops as
described below.

Once a run has sent an upload, every stop, Ctrl-C included, ends with advice to
pass `--burst 0` to a re-run within the next hour. A completed run gives the
same advice for any other bootstrap with this account.

### Stopped bootstrap uploads

The bootstrap never removes an intent. When an upload fails it stops, keeps
the intent and prints the recovery for that crate. Static stage diagnostics
distinguish a stop before the current crate's PUT from an attempted PUT with a
possibly unresolved outcome; they never print exception bodies or credentials.
A reservation failure identifies its precheck, source tree read, commit creation,
ref creation or readback stage. It makes no registry PUT for that coordinate in
that run. Any created intent remains reserved and still requires explicit owner
recovery; this message says nothing about writes from other runs.

For failures after a PUT:

- **HTTP 429 (definite rejection).** crates.io checks its rate limits before
  it reads the archive, and it publishes nothing for a 429. The bootstrap prints
  the retry time from crates.io's `Retry-After` header or its "try again
  after" detail. After that time, confirm the crate is still absent:
  `https://crates.io/api/v1/crates/NAME` returns 404 and the crates.io
  dashboard does not list it. Then remove the intent with the owner's GitHub
  session and re-run with `--burst 0`:

  ```sh
  gh api --method DELETE \
    repos/seraphinastudios/tilewright-renderer/git/refs/tags/crate-upload-intent/NAME/VERSION
  ```

- **No definite result** (timeout, connection loss, another error status or
  an unacknowledged response). The bootstrap checks registry reads for about a
  minute and continues if they confirm the crate. Otherwise the ambiguous-result
  rule above applies: keep the intent until crates.io authoritatively confirms
  that it accepted no write, for example through crates.io support.
- **Acknowledged but not yet visible.** Keep the intent, because a published
  coordinate keeps its reservation permanently, and re-run once the crate
  appears.

### Activation order

The original rollout disabled `publish-crate.yml` and `reconcile-crates.yml` on
2026-10-17. This historical sequence is not a claim about their current settings.
While the publisher is disabled, the final `dispatch` step of every
release that owns new coordinates fails after the release is published, as it
did for v1.12.0, v1.13.0 and v1.14.0. Their prepare and attest jobs succeeded,
so their evidence remains valid. Trusted Publishing cannot create crate names,
so the publisher cannot publish the first versions anyway. Activate in this
order:

1. Merge the bootstrap tooling and the exclusions below to `main`. Every merge
   to `main` starts a minor source release. Until v1.14.0's 0.3.0 crates exist
   on crates.io, its prepare job stops with "owned crate registry readiness
   unresolved". That job has read-only repository permissions and stops
   before attestation, tagging and release, so the failed run publishes
   nothing.
2. The owner runs the bootstrap for v1.14.0, as shown above, from a clean
   checkout of that `main`.
3. The owner configures each crate's GitHub trusted publisher on crates.io:
   repository owner `seraphinastudios`, repository `tilewright-renderer`,
   workflow `publish-crate.yml` and environment `crates-io-release`. crates.io
   records the repository owner's GitHub ID along with the owner and
   repository names, so renaming or transferring the repository or the
   organization requires reconfiguring the publishers.
4. The owner separately authorizes publisher activation and hourly reconciler
   activation. These are repository Actions settings; this sequence does not
   authorize an agent to change them. Approval to publish one exact batch does
   not authorize hourly reconciliation or publication of older eligible cohorts.

The 2026-10-31 owner approval for the eight 0.6.0 archives from immutable source
release `429775329` is batch-specific. It does not authorize enabling the hourly
reconciler or publishing older cohorts. Retained intents from its interrupted
publication require the same authoritative, explicit owner recovery above.

The owner subsequently selected preparation of a new reviewed 0.6.1 cohort,
retaining the unresolved 0.6.0 intent. All eight public libraries and their
internal exact dependency requirements advance together; this does not replace
the immutable 0.6.0 archives or establish their missing upload outcome. The
0.6.1 cohort belongs to immutable source release v1.20.0 (`429893199`).

After the 0.6.1 testkit upload received HTTP 403, the owner selected preparation
of a fresh reviewed 0.6.2 cohort, retaining the 0.6.1 records and unresolved
testkit intent. All eight public libraries and their internal exact dependency
requirements advance together again; the source-only CLI and web packages
inherit the same workspace version. This preparation does not alter older
release artifacts or intents, retry older coordinates, or authorize publication
or activation of the hourly reconciler. The owner must review the concrete new
release artifacts before authorizing publication.

From then on, merges release normally. A release that changes no packaged
crate content reuses the published archives, owns no new coordinates and
dispatches nothing. A release that changes packaged content bumps the Cargo
version and owns new coordinates; v1.15.0's 0.4.0 is the first after v1.14.0.
While the publisher is disabled, such a release's dispatch fails after the
release is published, and once separately authorized and active, reconciliation
publishes those releases, one per run. Later Cargo version bumps publish automatically.
crates.io's first version, 0.3.0, and 0.4.0 keep wgpu's default Direct3D 12
shader compiler, which prefers `dxcompiler.dll`, and request Vulkan on Windows
without checking for a system loader. From 0.4.1 the renderer selects FXC and
requests Vulkan only when that loader is present (see the [security
policy](../SECURITY.md#native-libraries-on-windows)).

### Excluded source releases

The owner decided that crates.io starts at 0.3.0. v1.12.0 (0.2.0) and v1.13.0
(0.2.1) own crate versions that were never published and must never be. The
`excluded` list in `policy/crate-release.json` records each such release by
source tag, release ID and Cargo version, and changes only through review.

- Reconciliation skips an excluded release and never dispatches it.
- Release evidence, and therefore `verify`, `confirm`, `upload` and the owner
  bootstrap, refuses an excluded release before reading anything else. It also
  refuses any manifest that contains an excluded coordinate: a policy crate at
  an excluded version.
- Every intent reservation refuses an excluded coordinate, so neither the
  publisher nor the bootstrap can reach a registry PUT for one.
- Anything inconsistent fails closed. That covers a tag or release ID that
  matches an entry only partly, an excluded release whose crates are at
  another version, and an excluded coordinate owned by another release.

Excluded releases stay in the source catalog, so their coordinates remain
owned and no later release can claim them.
