worker=target/debug/examples/worker
DEMO_COMPLETION_GATE="$tmp/complete" "$worker" queue:work php --max-time=20 --max-jobs=1 >"$tmp/first-worker.log" 2>&1 &
first_worker_pid=$!
first_attempt="handler Rust recibió 42 $uuid intento 1"

for _ in {1..100}; do
    if grep -Fqx "$first_attempt" "$tmp/first-worker.log"; then
        break
    fi
    if ! kill -0 "$first_worker_pid" 2>/dev/null; then
        cat "$tmp/first-worker.log"
        exit 1
    fi
    sleep 0.05
done

if ! grep -Fqx "$first_attempt" "$tmp/first-worker.log"; then
    cat "$tmp/first-worker.log"
    exit 1
fi
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" zcard "$key:reserved") == 1 ]]
reservation=$("${cli[@]}" zrange "$key:reserved" 0 0)
php -r '
    $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    exit($job["uuid"] === $argv[1] && $job["attempts"] === 1 ? 0 : 1);
' "$uuid" <<<"$reservation"

php demo/php/dispatch.php schema-v1
[[ $("${cli[@]}" llen "$key") == 1 ]]
"$worker" queue:work php --max-time=5 --stop-when-empty >"$tmp/second-worker.log" 2>&1
cat "$tmp/second-worker.log"
grep -Fxq 'esquema 41 calidad estándar' "$tmp/second-worker.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]
if grep -Fq 'handler Rust recibió' "$tmp/second-worker.log"; then exit 1; fi
[[ $("${cli[@]}" zcard "$key:reserved") == 1 ]]
[[ $("${cli[@]}" zrange "$key:reserved" 0 0) == "$reservation" ]]
kill -0 "$first_worker_pid"

touch "$tmp/complete"
wait "$first_worker_pid"
first_worker_pid=
cat "$tmp/first-worker.log"
[[ $(grep -Fc 'handler Rust recibió' "$tmp/first-worker.log") == 1 ]]
grep -Fxq 'miniatura 42 completada' "$tmp/first-worker.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
[[ $("${cli[@]}" zcard "$key:delayed") == 0 ]]
[[ $("${cli[@]}" llen "$key:rust-failed") == 0 ]]
