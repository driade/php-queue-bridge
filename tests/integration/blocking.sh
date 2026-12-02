worker=target/debug/examples/integration-worker
"$worker" php-queue:empty-reserve
wait_for_block() {
    for _ in {1..100}; do
        if "${cli[@]}" client list | grep -Eq 'flags=b.*cmd=blpop'; then return; fi
        kill -0 "$first_worker_pid"
        sleep 0.05
    done
    cat "$tmp/blocking.log"
    return 1
}

queue_prefix="${PHP_REDIS_PREFIX}queues:"
# Start empty, then dispatch with PHP while the worker is in BLPOP.
"${cli[@]}" lpop "$key" >/dev/null
"${cli[@]}" lpop "$key:notify" >/dev/null
DEMO_BLOCK_FOR=10 "$worker" queue:work php --max-jobs=1 --max-time=15 >"$tmp/blocking.log" 2>&1 &
first_worker_pid=$!
wait_for_block
php tests/integration/php/dispatch.php schema-v1
wait "$first_worker_pid"
first_worker_pid=
cat "$tmp/blocking.log"
grep -Fxq 'esquema 41 calidad estándar' "$tmp/blocking.log"
[[ $("${cli[@]}" llen "$key:notify") == 0 ]]

# A second reserve blocks while the first handler is running on the same driver.
php -r 'echo rtrim(file_get_contents($argv[1]), "\r\n");' "$tmp/job.json" | "${cli[@]}" -x rpush "$key" >/dev/null
"${cli[@]}" rpush "$key:notify" 1 >/dev/null
DEMO_BLOCK_FOR=10 DEMO_COMPLETION_GATE="$tmp/complete" "$worker" queue:work php \
    --concurrency=2 --max-jobs=2 --max-time=15 >"$tmp/blocking.log" 2>&1 &
first_worker_pid=$!
for _ in {1..100}; do
    if grep -Fq 'handler Rust recibió' "$tmp/blocking.log"; then break; fi
    kill -0 "$first_worker_pid"
    sleep 0.05
done
grep -Fq 'handler Rust recibió' "$tmp/blocking.log"
wait_for_block
touch "$tmp/complete"
for _ in {1..100}; do
    if [[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]; then break; fi
    sleep 0.05
done
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
php tests/integration/php/dispatch.php schema-v1
wait "$first_worker_pid"
first_worker_pid=
grep -Fxq 'miniatura 42 completada' "$tmp/blocking.log"
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]

DEMO_BLOCK_FOR=10 "$worker" queue:work php --max-time=15 >"$tmp/blocking.log" 2>&1 &
first_worker_pid=$!
wait_for_block
kill -TERM "$first_worker_pid"
for _ in {1..100}; do
    if ! kill -0 "$first_worker_pid" 2>/dev/null; then break; fi
    sleep 0.05
done
if kill -0 "$first_worker_pid" 2>/dev/null; then exit 1; fi
wait "$first_worker_pid"
first_worker_pid=
[[ $("${cli[@]}" llen "$key") == 0 ]]
echo 'Blocking reserve woke on PHP dispatch and stopped on SIGTERM'

# Both queues contain a PHP job before the worker takes its first reservation.
php tests/integration/php/dispatch.php blocking-priority
DEMO_BLOCK_FOR=1 "$worker" queue:work php --queue=high,low --max-jobs=2 --max-time=10 \
    >"$tmp/priority.log" 2>&1
cat "$tmp/priority.log"
grep '^blocking probe' "$tmp/priority.log" | awk '{print $3, $4}' >"$tmp/actual-priority"
printf 'high high\nlow low\n' >"$tmp/expected-priority"
cmp "$tmp/expected-priority" "$tmp/actual-priority"

# A delayed PHP job has no notification until migration. The finite BLPOP
# wait must expire and check the delayed set again.
php tests/integration/php/dispatch.php blocking-delayed
[[ $("${cli[@]}" zcard "${queue_prefix}high:delayed") == 1 ]]
DEMO_BLOCK_FOR=1 "$worker" queue:work php --queue=high,low --sleep=0 --max-jobs=1 --max-time=10 \
    >"$tmp/blocking-delayed.log" 2>&1
grep -Fq 'blocking probe delayed high ' "$tmp/blocking-delayed.log"

# Two waiting workers compete for two different queues. Both notifications
# and both PHP messages must be consumed exactly once.
DEMO_BLOCK_FOR=1 "$worker" queue:work php --queue=high,low --sleep=0 --max-jobs=1 --max-time=10 \
    >"$tmp/competitor-a.log" 2>&1 &
first_worker_pid=$!
DEMO_BLOCK_FOR=1 "$worker" queue:work php --queue=high,low --sleep=0 --max-jobs=1 --max-time=10 \
    >"$tmp/competitor-b.log" 2>&1 &
second_worker_pid=$!
for _ in {1..100}; do
    if [[ $("${cli[@]}" client list | grep -Ec 'flags=b.*cmd=blpop') == 2 ]]; then break; fi
    kill -0 "$first_worker_pid" "$second_worker_pid"
    sleep 0.05
done
[[ $("${cli[@]}" client list | grep -Ec 'flags=b.*cmd=blpop') == 2 ]]
php tests/integration/php/dispatch.php blocking-priority
wait "$first_worker_pid"
first_worker_pid=
wait "$second_worker_pid"
second_worker_pid=
cat "$tmp/competitor-a.log" "$tmp/competitor-b.log" | grep '^blocking probe' >"$tmp/competing-jobs"
[[ $(wc -l <"$tmp/competing-jobs" | tr -d ' ') == 2 ]]
[[ $(grep -c '^blocking probe high high ' "$tmp/competing-jobs") == 1 ]]
[[ $(grep -c '^blocking probe low low ' "$tmp/competing-jobs") == 1 ]]
for queue in high low; do
    [[ $("${cli[@]}" llen "${queue_prefix}${queue}") == 0 ]]
    [[ $("${cli[@]}" llen "${queue_prefix}${queue}:notify") == 0 ]]
    [[ $("${cli[@]}" zcard "${queue_prefix}${queue}:reserved") == 0 ]]
    [[ $("${cli[@]}" zcard "${queue_prefix}${queue}:delayed") == 0 ]]
done
echo 'Priority, delayed migration and two competing blocking workers verified'
