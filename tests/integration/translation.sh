"${cli[@]}" lindex "$key" 0 | php -r '
    $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    $job["data"]["commandName"] = "SinMapeo";
    echo json_encode($job, JSON_THROW_ON_ERROR);
' | "${cli[@]}" -x lpush "$key" >/dev/null
"${cli[@]}" lpush "$key" '{malformado' >/dev/null
php -r '
    $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    $job["data"]["command"] = str_replace("s:6:\"tenant\";", "s:6:\"sqlite\";", $job["data"]["command"], $count);
    if ($count !== 1) exit(1);
    echo json_encode($job, JSON_THROW_ON_ERROR);
' <"$tmp/job.json" | "${cli[@]}" -x lpush "$key" >/dev/null
php -r '
    $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    $job["data"]["command"] = str_replace("i:320;", "s:3:\"320\";", $job["data"]["command"], $count);
    if ($count !== 1) exit(1);
    echo json_encode($job, JSON_THROW_ON_ERROR);
' <"$tmp/job.json" | "${cli[@]}" -x lpush "$key" >/dev/null
"${cli[@]}" rpush "$key:notify" 1 1 1 1 >/dev/null

php tests/integration/php/dispatch.php cycle >/dev/null

for invalid in '{"attempts":1e309}' '{"attempts":-1}' '{"attempts":0.5}' '{"attempts":4294967295}'; do
    "${cli[@]}" rpush "$key" "$invalid" >/dev/null
    "${cli[@]}" rpush "$key:notify" 1 >/dev/null
done

target/debug/examples/integration-worker queue:work php --sleep=1 --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/worker.log"
grep -Fq "handler Rust recibió 42 $uuid intento 1" "$tmp/worker.log"
grep -Fq "handler Rust recibió 42 $uuid intento 2" "$tmp/worker.log"
grep -q 'miniatura 42 completada' "$tmp/worker.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
[[ $("${cli[@]}" zcard "$key:delayed") == 0 ]]
[[ $("${cli[@]}" llen "$key:rust-rejected") == 9 ]]
[[ $("${cli[@]}" lindex "$key:rust-rejected" 2) == '{malformado' ]]
[[ $("${cli[@]}" llen "$key:notify") == 0 ]]
grep -Fq 'unmapped PHP job SinMapeo' "$tmp/worker.log"
grep -Fq 'Dimensiones.w: expected u32' "$tmp/worker.log"
grep -Fq 'expected Eloquent connection Some("tenant")' "$tmp/worker.log"
grep -Fq 'objetos: cyclic PHP reference' "$tmp/worker.log"
