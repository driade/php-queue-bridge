use std::io;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use laravel::queue::{Driver, Failed, JobId, QueueSizes, Reservation, ReservedJob};
use redis::{Script, aio::MultiplexedConnection};
use serde_json::Value;

pub struct PhpRedis {
    client: redis::Client,
    blocking: Mutex<Option<MultiplexedConnection>>,
    block_for: Option<Duration>,
    redis: MultiplexedConnection,
    prefix: String,
}

pub struct PhpReservation {
    redis: MultiplexedConnection,
    queue: String,
    key: String,
    raw: Vec<u8>,
    payload: String,
    attempts: u32,
}

const RESERVE: &str = r#"
for i = 3, 4 do
    local ready = redis.call('ZRANGEBYSCORE', KEYS[i], '-inf', ARGV[1], 'LIMIT', 0, 100)
    for _, job in ipairs(ready) do
        redis.call('ZREM', KEYS[i], job)
        redis.call('RPUSH', KEYS[1], job)
        redis.call('RPUSH', KEYS[2], 1)
    end
end
local pending_count = redis.call('LLEN', KEYS[1])
if pending_count == 0 then return nil end
-- shortcut: scans active payloads to include PHP-owned reservations; revisit for large active sets.
local active_ids = {}
for _, active in ipairs(redis.call('ZRANGE', KEYS[4], 0, -1)) do
    local valid, other = pcall(cjson.decode, active)
    if valid and type(other) == 'table' and type(other.uuid) == 'string' then
        active_ids[other.uuid] = true
    end
end
for candidate = 1, pending_count do
    local job = redis.call('LINDEX', KEYS[1], 0)
    if not job then return nil end
    local ok, payload = pcall(cjson.decode, job)
    if not ok or type(payload) ~= 'table' or type(payload.attempts) ~= 'number'
    or payload.attempts ~= payload.attempts or payload.attempts < 0
    or payload.attempts >= 4294967295 or payload.attempts % 1 ~= 0 then
        redis.call('RPUSH', KEYS[5], job)
        redis.call('LPOP', KEYS[1])
        redis.call('LPOP', KEYS[2])
        return {0, ''}
    end
    payload.attempts = payload.attempts + 1
    local encoded, reserved = pcall(cjson.encode, payload)
    if not encoded then
        redis.call('RPUSH', KEYS[5], job)
        redis.call('LPOP', KEYS[1])
        redis.call('LPOP', KEYS[2])
        return {0, ''}
    end
    if active_ids[payload.uuid] then
        redis.call('LPOP', KEYS[1])
        redis.call('RPUSH', KEYS[1], job)
    else
        payload.__php_queue_bridge_reservation = ARGV[3]
        reserved = cjson.encode(payload)
        redis.call('ZADD', KEYS[4], ARGV[2], reserved)
        redis.call('LPOP', KEYS[1])
        redis.call('LPOP', KEYS[2])
        return {1, reserved}
    end
end
return {2, ''}
"#;

const RESTORE_NOTIFICATION: &str = r#"
if redis.call('LLEN', KEYS[1]) > redis.call('LLEN', KEYS[2]) then
    return redis.call('LPUSH', KEYS[2], ARGV[1])
end
return 0
"#;

const SETTLE: &str = r#"
local expires = redis.call('ZSCORE', KEYS[1], ARGV[1])
if not expires or tonumber(expires) <= tonumber(ARGV[2]) then return 0 end
if ARGV[3] == 'renew' then
    redis.call('ZADD', KEYS[1], ARGV[4], ARGV[1])
else
    if ARGV[3] == 'release' then redis.call('ZADD', KEYS[2], ARGV[4], ARGV[1]) end
    if ARGV[3] == 'reject' then redis.call('RPUSH', KEYS[2], ARGV[1]) end
    redis.call('ZREM', KEYS[1], ARGV[1])
end
return 1
"#;

const REPLAY_REJECTED: &str = r#"
if redis.call('LINDEX', KEYS[1], ARGV[1]) ~= ARGV[2] then return 0 end
for i = 2, 3 do
    local kind = redis.call('TYPE', KEYS[i]).ok
    if kind ~= 'none' and kind ~= 'list' then
        return redis.error_reply('replay destination is not a list')
    end
end
redis.call('RPUSH', KEYS[2], ARGV[2])
redis.call('RPUSH', KEYS[3], 1)
redis.call('LREM', KEYS[1], 1, ARGV[2])
return 1
"#;

static RESERVE_SCRIPT: LazyLock<Script> = LazyLock::new(|| Script::new(RESERVE));
static RESTORE_NOTIFICATION_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| Script::new(RESTORE_NOTIFICATION));
static SETTLE_SCRIPT: LazyLock<Script> = LazyLock::new(|| Script::new(SETTLE));
static REPLAY_SCRIPT: LazyLock<Script> = LazyLock::new(|| Script::new(REPLAY_REJECTED));

static SIZES_SCRIPT: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r#"
return {
    redis.call('LLEN', KEYS[1]),
    redis.call('ZCARD', KEYS[2]),
    redis.call('ZCARD', KEYS[3])
}
"#,
    )
});

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn error(message: impl ToString) -> laravel::Error {
    laravel::Error::new(500u16, io::Error::other(message.to_string()))
}

impl PhpRedis {
    pub async fn connect(url: &str, prefix: impl Into<String>) -> laravel::Result<Self> {
        let client = redis::Client::open(url).map_err(error)?;
        let redis = client
            .get_multiplexed_async_connection()
            .await
            .map_err(error)?;
        Ok(Self {
            client,
            blocking: Mutex::new(None),
            block_for: None,
            redis,
            prefix: prefix.into(),
        })
    }

    /// Wait up to this duration for a notification after checking every queue.
    /// A zero duration disables blocking. Delayed jobs are checked again after the wait.
    pub fn with_block_for(mut self, duration: Duration) -> Self {
        self.block_for = (!duration.is_zero()).then_some(duration);
        self
    }

    async fn wait(&self, queues: &[String], duration: Duration) -> laravel::Result<()> {
        let taken = self
            .blocking
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let mut blocking = match taken {
            Some(connection) => connection,
            None => self
                .client
                .get_multiplexed_async_connection()
                .await
                .map_err(error)?,
        };
        let response_timeout = duration.saturating_add(Duration::from_secs(5));
        blocking.set_response_timeout(response_timeout);
        let notify: Vec<String> = queues
            .iter()
            .map(|queue| format!("{}queues:{queue}:notify", self.prefix))
            .collect();
        let notified: Option<(String, Vec<u8>)> = tokio::time::timeout(
            response_timeout,
            redis::cmd("BLPOP")
                .arg(notify)
                .arg(duration.as_secs_f64())
                .query_async(&mut blocking),
        )
        .await
        .map_err(error)?
        .map_err(error)?;
        *self
            .blocking
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(blocking);
        if let Some((key, token)) = notified {
            // Another worker may have reserved the last job after BLPOP consumed its token.
            let ready = key
                .strip_suffix(":notify")
                .ok_or_else(|| error("invalid notification key"))?;
            let _: usize = RESTORE_NOTIFICATION_SCRIPT
                .key(ready)
                .key(&key)
                .arg(token)
                .invoke_async(&mut self.redis.clone())
                .await
                .map_err(error)?;
        }
        Ok(())
    }

    /// Requeue a rejected message after the running application's schema can read it.
    ///
    /// The caller selects the list index and UUID observed in the rejected queue.
    /// The move returns false if that entry has disappeared or moved. The bytes,
    /// dispatch time and attempt count are carried over from the rejected entry.
    pub async fn replay_rejected(
        &self,
        queue: &str,
        index: u32,
        id: JobId,
    ) -> laravel::Result<bool> {
        let key = format!("{}queues:{queue}", self.prefix);
        let rejected = format!("{key}:rust-rejected");
        let mut redis = self.redis.clone();
        let raw: Option<Vec<u8>> = redis::cmd("LINDEX")
            .arg(&rejected)
            .arg(index)
            .query_async(&mut redis)
            .await
            .map_err(error)?;
        let Some(raw) = raw else { return Ok(false) };
        let payload = serde_json::from_slice::<Value>(&raw).map_err(error)?;
        let actual_id = payload["uuid"]
            .as_str()
            .ok_or_else(|| error("rejected payload has no UUID"))?
            .parse::<JobId>()
            .map_err(error)?;
        if actual_id != id {
            return Ok(false);
        }
        let attempts = payload["attempts"]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok());
        if !matches!(attempts, Some(value) if value < u32::MAX) {
            return Err(error("rejected payload has an invalid attempt count"));
        }
        super::translate(&payload, now()).map_err(error)?;

        REPLAY_SCRIPT
            .key(rejected)
            .key(&key)
            .key(format!("{key}:notify"))
            .arg(index)
            .arg(raw)
            .invoke_async(&mut redis)
            .await
            .map_err(error)
    }
}

impl Driver for PhpRedis {
    type Job = PhpReservation;

    async fn push(&self, _: &str, _: String, _: Duration) -> laravel::Result<()> {
        Err(error("the Laravel PHP connection is consume-only"))
    }

    async fn clear(&self, _: &str) -> laravel::Result<u64> {
        Err(error("clear is unsupported on the Laravel PHP connection"))
    }

    async fn sizes(&self, queue: &str) -> laravel::Result<Option<QueueSizes>> {
        let key = format!("{}queues:{queue}", self.prefix);
        let (pending, delayed, reserved): (u64, u64, u64) = SIZES_SCRIPT
            .key(&key)
            .key(format!("{key}:delayed"))
            .key(format!("{key}:reserved"))
            .invoke_async(&mut self.redis.clone())
            .await
            .map_err(error)?;
        Ok(Some(QueueSizes {
            pending,
            delayed,
            reserved,
            ..QueueSizes::default()
        }))
    }

    async fn reserve(&self, queues: &[String]) -> laravel::Result<Option<Self::Job>> {
        if queues.is_empty() {
            return Ok(None);
        }
        if let Some(job) = self.take(queues).await? {
            return Ok(Some(job));
        }
        if let Some(duration) = self.block_for {
            self.wait(queues, duration).await?;
            return self.take(queues).await;
        }
        Ok(None)
    }
}

impl PhpRedis {
    async fn take(&self, queues: &[String]) -> laravel::Result<Option<PhpReservation>> {
        let mut redis = self.redis.clone();
        for queue in queues {
            let key = format!("{}queues:{queue}", self.prefix);
            loop {
                let time = now();
                let raw: Option<(u8, Vec<u8>)> = RESERVE_SCRIPT
                    .key(&key)
                    .key(format!("{key}:notify"))
                    .key(format!("{key}:delayed"))
                    .key(format!("{key}:reserved"))
                    .key(format!("{key}:rust-rejected"))
                    .arg(time)
                    .arg(time + laravel::queue::LEASE.as_secs() as i64)
                    .arg(laravel::str::uuid7().to_string())
                    .invoke_async(&mut redis)
                    .await
                    .map_err(error)?;
                let Some((status, raw)) = raw else { break };
                if status == 2 {
                    break;
                }
                if status == 0 {
                    eprintln!("Rejected malformed Laravel PHP payload from {queue}");
                    continue;
                }
                let php = serde_json::from_slice::<Value>(&raw);
                let attempts = php
                    .as_ref()
                    .ok()
                    .and_then(|php| php["attempts"].as_u64())
                    .and_then(|value| u32::try_from(value).ok());
                let mut reservation = PhpReservation {
                    redis: redis.clone(),
                    queue: queue.clone(),
                    key: key.clone(),
                    raw,
                    payload: String::new(),
                    attempts: attempts.unwrap_or_default(),
                };
                let translated = php.map_err(|error| error.to_string()).and_then(|php| {
                    attempts.ok_or("invalid number of attempts")?;
                    super::translate(&php, time)
                });
                match translated {
                    Ok(payload) => {
                        reservation.payload = payload;
                        return Ok(Some(reservation));
                    }
                    Err(reason) => {
                        reservation.settle("reject", "rust-rejected", 0).await?;
                        eprintln!("Rejected Laravel PHP job from {queue}: {reason}");
                    }
                }
            }
        }
        Ok(None)
    }
}

impl PhpReservation {
    async fn settle(
        &self,
        operation: &str,
        destination: &str,
        at: i64,
    ) -> laravel::Result<Reservation> {
        let changed: bool = SETTLE_SCRIPT
            .key(format!("{}:reserved", self.key))
            .key(format!("{}:{destination}", self.key))
            .arg(&self.raw)
            .arg(now())
            .arg(operation)
            .arg(at)
            .invoke_async(&mut self.redis.clone())
            .await
            .map_err(error)?;
        Ok(if changed {
            Reservation::Held
        } else {
            Reservation::Lost
        })
    }
}

impl ReservedJob for PhpReservation {
    fn queue(&self) -> &str {
        &self.queue
    }
    fn payload(&self) -> &str {
        &self.payload
    }
    fn attempts(&self) -> u32 {
        self.attempts
    }

    async fn renew(&self) -> laravel::Result<Reservation> {
        self.settle(
            "renew",
            "reserved",
            now() + laravel::queue::LEASE.as_secs() as i64,
        )
        .await
    }

    async fn delete(&self) -> laravel::Result<Reservation> {
        self.settle("delete", "reserved", 0).await
    }

    async fn fail(&self, _: &laravel::Error) -> laravel::Result<Failed> {
        Ok(match self.settle("reject", "rust-failed", 0).await? {
            Reservation::Held => Failed::Kept,
            Reservation::Lost => Failed::Lost,
        })
    }

    async fn release(&self, delay: Duration) -> laravel::Result<Reservation> {
        self.settle(
            "release",
            "delayed",
            now().saturating_add(delay.as_secs().min(i64::MAX as u64) as i64),
        )
        .await
    }
}
