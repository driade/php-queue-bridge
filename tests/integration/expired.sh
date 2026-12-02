"${cli[@]}" lpop "$key" >/dev/null
"${cli[@]}" lpop "$key:notify" >/dev/null
# Simulate a worker which died after reserving the original job once.
php -r '
    $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    $job["attempts"] = 1;
    echo json_encode($job, JSON_THROW_ON_ERROR);
' <"$tmp/job.json" | "${cli[@]}" -x zadd "$key:reserved" "$(( $(date +%s) - 1 ))" >/dev/null
target/debug/examples/integration-worker queue:work php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/recovered.log"
grep -Fq "handler Rust recibió 42 $uuid intento 2" "$tmp/recovered.log"
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
