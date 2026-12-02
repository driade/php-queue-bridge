"${cli[@]}" lpop "$key" >/dev/null
"${cli[@]}" lpop "$key:notify" >/dev/null
# A missing required model follows the job's failure policy and retains its payload.
php -r '(new PDO("sqlite:".getenv("DB_DATABASE")))->exec("DELETE FROM pedidos WHERE id = 42");'
"${cli[@]}" -x rpush "$key" <"$tmp/job.json" >/dev/null
"${cli[@]}" rpush "$key:notify" 1 >/dev/null
target/debug/examples/integration-worker queue:work php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/missing.log"
if grep -Fq 'handler Rust recibió' "$tmp/missing.log"; then exit 1; fi
[[ $("${cli[@]}" llen "$key:rust-failed") == 1 ]]
"${cli[@]}" lindex "$key:rust-failed" 0 | php -r '
    $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    exit($job["uuid"] === $argv[1] && isset($job["data"]["command"]) ? 0 : 1);
' "$uuid"
