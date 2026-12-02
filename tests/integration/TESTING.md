# Integration tests

The suite requires PHP 8.4 with `pdo_sqlite`, Composer 2, Redis, and
nightly Rust. Run it from the repository root:

```sh
bash tests/integration/check.sh
```

Each case starts a temporary Redis instance on port 16389, which you can
override with `DEMO_REDIS_PORT`, and uses temporary SQLite databases.
To run one case, use `bash tests/integration/check.sh <case>`.

| Case | What it verifies |
|---|---|
| `translation` | Converts DTOs and Eloquent references, validates the tenant connection, isolates incompatible messages, and retries with the same UUID. |
| `expired` | Recovers an expired reservation and carries over the attempt count. |
| `delayed` | Processes a message once its delay expires. |
| `missing` | Records the original payload when a required model is missing and the Rust job is configured to fail. |
| `roundtrip` | Returns a job from Rust to PHP. PHP verifies the UUID, Redis ID, attempt count, and original `data.command` bytes before executing and acknowledging it. |
| `wire` | Verifies that PHP rejects invalid UTF-8 before enqueueing and that Rust recovers the original bytes from a base64 string. |
| `legacy` | Consumes a legacy `Serializable` object with the `C:` tag using a format-specific converter. |
| `schema` | Consumes two versions of the same PHP job and checks missing fields, explicit `null`, and conflicting aliases. |
| `eloquent-collection` | Restores a collection in dispatch order, skips a deleted model, and loads a nested relation from a reference using a `morphMap` alias. |
| `concurrent` | Runs two Rust workers on the same queue. The second processes a different job while the first job retains its reservation. |
| `replay` | Requeues a rejected message after a schema correction and verifies the example handler's persisted effect after duplicate delivery. |
| `blocking` | Checks an empty reserve beyond the client timeout, PHP wakeups, acknowledgements during another wait, SIGTERM, queue priority, delayed migration and competing workers. |
| `reservations` | Rejects an expired owner, retains duplicate deliveries through retries, checks counts and prevents orphan notifications during a competing reservation. Requires Python 3. |
| `consumer` | Builds a separate Laravel Rust application that consumes a PHP job and replays a rejected message with its own command. |

The [GitHub Actions workflow](../../.github/workflows/integration.yml) runs
all 14 cases for all four PHP producer versions on pushes and pull requests.
It uses PHP 8.4, the December 1, 2026 Rust nightly, and a separate Composer
lockfile per Laravel PHP version. The local script defaults to Laravel 13.

| PHP producer | Verified Illuminate version | Command |
|---|---|---|
| Laravel 10 | 10.49.0 | `DEMO_LARAVEL_VERSION=10 bash tests/integration/check.sh` |
| Laravel 11 | 11.51.0 | `DEMO_LARAVEL_VERSION=11 bash tests/integration/check.sh` |
| Laravel 12 | 12.75.0 | `DEMO_LARAVEL_VERSION=12 bash tests/integration/check.sh` |
| Laravel 13 | 13.45.0 | `DEMO_LARAVEL_VERSION=13 bash tests/integration/check.sh` |

## Verify the distributable crates

```sh
DEMO_CONSUMER_PACKAGE=1 DEMO_LARAVEL_VERSION=10 bash tests/integration/check.sh consumer
DEMO_CONSUMER_PACKAGE=1 DEMO_LARAVEL_VERSION=11 bash tests/integration/check.sh consumer
DEMO_CONSUMER_PACKAGE=1 DEMO_LARAVEL_VERSION=12 bash tests/integration/check.sh consumer
DEMO_CONSUMER_PACKAGE=1 DEMO_LARAVEL_VERSION=13 bash tests/integration/check.sh consumer
```

Cargo builds and verifies the two `.crate` archives in `target/package/`.
The consumer resolves both versions from the extracted archives through
a temporary `[patch.crates-io]` configuration. It then verifies job
consumption and replay against Redis. CI runs this check on all four Laravel
PHP versions.

To enable blocking reads in an application, construct the driver with
`PhpRedis::connect(...).await?.with_block_for(Duration::from_secs(5))`.
The zero/default setting polls. Delayed jobs are checked again after the
finite wait expires. The dedicated waiting connection is discarded when
its reserve future is cancelled.

## Reservation lookup cost

To avoid running the same UUID concurrently, reservation scans the active
Redis payloads, including reservations created by PHP workers. The cost is
linear in the active set and payload size. An empty ready queue skips this
scan. Large active sets can block other Redis commands during the Lua script.

A local macOS check with 1 KiB command bodies, five script executions per
case, measured median Redis execution times of 0.427 ms (100 active),
3.938 ms (1,000), and 40.087 ms (10,000). Ranges were 0.421–0.476,
3.830–4.067, and 38.597–42.176 ms respectively. Empty-queue medians stayed
at 0.016–0.018 ms. Each successful reservation was checked and removed;
all original active reservations remained. These are isolated script costs,
not end-to-end worker throughput or a production capacity guarantee.
