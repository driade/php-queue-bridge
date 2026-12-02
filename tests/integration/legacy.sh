"${cli[@]}" lpop "$key" >/dev/null
"${cli[@]}" lpop "$key:notify" >/dev/null
php tests/integration/php/dispatch.php legacy
"${cli[@]}" lindex "$key" 0 | php -r '
    $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    exit(str_contains($job["data"]["command"], "C:") && str_contains($job["data"]["command"], "{v1:42}") ? 0 : 1);
'
target/debug/examples/integration-worker queue:work php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/legacy.log"
grep -Fxq 'Rust recuperó el valor heredado 42' "$tmp/legacy.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
[[ $("${cli[@]}" llen "$key:rust-rejected") == 0 ]]
