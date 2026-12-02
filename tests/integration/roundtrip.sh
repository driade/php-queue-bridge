target/debug/examples/integration-worker queue:work php --max-time=15 --max-jobs=1 2>&1 | tee "$tmp/rust.log"
grep -Fq "handler Rust recibió 42 $uuid intento 1" "$tmp/rust.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
[[ $("${cli[@]}" zcard "$key:delayed") == 1 ]]

php tests/integration/php/dispatch.php consume "$tmp/job.json" | tee "$tmp/php.log"
grep -Fxq 'handler PHP completó 42' "$tmp/php.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" llen "$key:notify") == 0 ]]
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
[[ $("${cli[@]}" zcard "$key:delayed") == 0 ]]
