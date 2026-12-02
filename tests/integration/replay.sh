worker=target/debug/examples/integration-worker
rejected="$key:rust-rejected"

"${cli[@]}" lpop "$key" >/dev/null
"${cli[@]}" lpop "$key:notify" >/dev/null
php tests/integration/php/dispatch.php replay
replay_uuid=$("${cli[@]}" lindex "$key" 0 | php -r '
    $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    echo $job["uuid"];
')
"$worker" queue:work php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/rejected.log"
grep -Fq 'versión del formato pendiente de habilitar' "$tmp/rejected.log"
[[ $("${cli[@]}" llen "$rejected") == 1 ]]
[[ $("${cli[@]}" llen "$key") == 0 ]]
"${cli[@]}" lindex "$rejected" 0 >"$tmp/replay.json"

if "$worker" php-queue:replay miniaturas 0 "$replay_uuid" >"$tmp/incompatible.log" 2>&1; then exit 1; fi
grep -Fq 'versión del formato pendiente de habilitar' "$tmp/incompatible.log"
[[ $("${cli[@]}" llen "$rejected") == 1 ]]
[[ $("${cli[@]}" llen "$key") == 0 ]]

export DEMO_REPLAY_SCHEMA_READY=1
if "$worker" php-queue:replay miniaturas 0 '00000000-0000-0000-0000-000000000001'; then exit 1; fi
"$worker" php-queue:replay miniaturas 0 "$replay_uuid"
[[ $("${cli[@]}" llen "$rejected") == 0 ]]
"${cli[@]}" lindex "$key" 0 | cmp "$tmp/replay.json" -
if "$worker" php-queue:replay miniaturas 0 "$replay_uuid"; then exit 1; fi
[[ $("${cli[@]}" llen "$key") == 1 ]]

"$worker" queue:work php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/replay-first.log"
grep -Fxq "replay $replay_uuid intento 2 efectos nuevos 1" "$tmp/replay-first.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]

# Simulate a duplicate of the saved entry returning after its first successful execution.
php -r 'echo rtrim(stream_get_contents(STDIN), "\r\n");' <"$tmp/replay.json" \
    | "${cli[@]}" -x rpush "$rejected" >/dev/null
"$worker" php-queue:replay miniaturas 0 "$replay_uuid"
"$worker" queue:work php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/replay-duplicate.log"
grep -Fxq "replay $replay_uuid intento 2 efectos nuevos 0" "$tmp/replay-duplicate.log"
php -r '
    $rows = (new PDO("sqlite:".getenv("DB_DATABASE")))
        ->query("SELECT uuid, imagen FROM demo_replay_effects")->fetchAll(PDO::FETCH_ASSOC);
    exit($rows === [["uuid" => $argv[1], "imagen" => 42]] ? 0 : 1);
' "$replay_uuid"
[[ $("${cli[@]}" llen "$rejected") == 0 ]]
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" llen "$key:notify") == 0 ]]
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
