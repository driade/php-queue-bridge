"${cli[@]}" lpop "$key" >/dev/null
"${cli[@]}" lpop "$key:notify" >/dev/null
php tests/integration/php/dispatch.php schema-v1
php tests/integration/php/dispatch.php schema-v2
[[ $("${cli[@]}" llen "$key") == 5 ]]

target/debug/examples/integration-worker queue:work php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/schema.log"
grep -Fxq 'esquema 41 calidad estándar' "$tmp/schema.log"
grep -Fxq 'esquema 42 calidad alta' "$tmp/schema.log"
grep -Fxq 'esquema 43 calidad null' "$tmp/schema.log"
grep -Fxq 'esquema 45 calidad alta' "$tmp/schema.log"
[[ $(grep -c '^esquema ' "$tmp/schema.log") == 4 ]]
grep -Fq 'idImagen: conflicting PHP property aliases' "$tmp/schema.log"
[[ $("${cli[@]}" llen "$key:rust-rejected") == 1 ]]
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
