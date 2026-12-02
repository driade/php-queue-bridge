"${cli[@]}" lpop "$key" >/dev/null
"${cli[@]}" lpop "$key:notify" >/dev/null
php tests/integration/php/dispatch.php eloquent-collection
"${cli[@]}" lindex "$key" 0 | php -r '
    require getenv("DEMO_PHP_AUTOLOAD");
    $expectedClass = method_exists(\Illuminate\Contracts\Database\ModelIdentifier::class, "useMorphMap")
        ? "pedido" : "App\\Jobs\\Pedido";
    $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    $command = $job["data"]["command"];
    if (!str_contains($command, serialize("class").serialize($expectedClass)) || !str_contains($command, "lineas.pedido")) {
        fwrite(STDERR, "Unexpected Eloquent payload: ".$command.PHP_EOL);
        exit(1);
    }
'
target/debug/examples/integration-worker queue:work php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/eloquent.log"
grep -Fxq 'colección Eloquent 43,42; relación anidada posterior-43' "$tmp/eloquent.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" llen "$key:rust-rejected") == 0 ]]
[[ $("${cli[@]}" llen "$key:rust-failed") == 0 ]]
