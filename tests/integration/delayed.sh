"${cli[@]}" lpop "$key" >/dev/null
"${cli[@]}" lpop "$key:notify" >/dev/null
# A delayed message becomes eligible without being pushed into the ready list.
"${cli[@]}" -x zadd "$key:delayed" "$(( $(date +%s) + 2 ))" <"$tmp/job.json" >/dev/null
target/debug/examples/integration-worker queue:work php --sleep=1 --max-time=15 --max-jobs=2 2>&1 | tee "$tmp/delayed.log"
grep -Fq "handler Rust recibió 42 $uuid intento 2" "$tmp/delayed.log"
[[ $("${cli[@]}" zcard "$key:delayed") == 0 ]]
