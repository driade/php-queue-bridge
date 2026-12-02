"${cli[@]}" lpop "$key" >/dev/null
"${cli[@]}" lpop "$key:notify" >/dev/null
php tests/integration/php/dispatch.php wire | tee "$tmp/php-wire.log"
grep -Fxq 'Laravel rechazó los bytes sin codificar' "$tmp/php-wire.log"
[[ $("${cli[@]}" llen "$key") == 1 ]]
target/debug/examples/integration-worker queue:work php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/rust-wire.log"
grep -Fxq 'Rust recuperó los bytes 00ff' "$tmp/rust-wire.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
