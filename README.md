# php-queue-bridge

Consume Laravel PHP jobs from Redis with Laravel Rust's `queue:work`.
The adapter converts PHP job properties into Rust types and uses the
original Redis reservation to acknowledge or retry the message.

Version 0.0.1 has been verified with Laravel PHP 12.75.0 and 13.45.0,
using Laravel Rust 0.1.4.
[Integration tests](tests/integration/TESTING.md)

## Install and run

Check out this repository alongside your Laravel Rust application and
add the crate to your application's `Cargo.toml`:

```toml
[dependencies]
php-queue-bridge = { path = "../php-queue-bridge" }
```

1. Register `PhpRedis` with `app.queue().extend(...)` and configure a queue
   connection using `ConnectionConfig::custom(...)`. Use the same Redis URL
   and key prefix as your PHP app. See the [minimal worker](examples/worker.rs).
2. Map the PHP class to a Rust job. Properties with the same name map
   automatically. Use `field` for a different name or `alias` for an old name:

   ```rust
   use laravel::queue::{Queueable, job};
   use php_queue_bridge::FromPhpJob;

   #[derive(Queueable, FromPhpJob)]
   #[php_job(class = r"App\Jobs\EsquemaMiniatura")]
   struct Thumbnail {
       #[php_job(field = "imagenId")]
       image_id: u64,
   }

   #[job]
   impl Thumbnail {
       async fn handle(self) {
           println!("Processing image {}", self.image_id);
       }
   }
   ```

3. Route the jobs you want Rust to process to a separate Redis queue.
   Run your application's `queue:work` with the configured connection. To start
   the included worker, set `PHP_REDIS_URL` and, if needed,
   `PHP_REDIS_PREFIX`, then run:

   ```sh
   cargo +nightly run --example worker -- queue:work php
   ```

Delivery is at least once. Make the Rust handler idempotent if it writes
to a database or calls another service. The adapter stores incompatible
messages in `rust-rejected` and permanent failures in `rust-failed`.
Use `PhpRedis::replay_rejected` to requeue a rejected message after updating
its mapping.

## Not yet supported

- An indexed lookup for active reservations: reserving a job currently scans
  the active payloads, so large active sets increase Redis script time.
- Queue backends other than Redis, Redis Cluster routing, and publishing
  or clearing PHP queues through this driver.
- Encrypted jobs, PHP closures, chains, batches, PHP middleware,
  uniqueness locks, and PHP failure callbacks. The Rust handler sets
  retry limits, backoff, and timeouts.
- Built-in conversion for SPL classes or arbitrary custom object
  formats. Shared references become independent values, and cycles
  are rejected.
- Dynamic Eloquent connections and automatic restoration of models
  inside arrays or DTOs. Direct model fields can be restored, and
  relations can use a Rust loader callback.
- Automatic replay of permanently failed jobs or malformed messages
  without a UUID.

## License

[MIT](LICENSE)
