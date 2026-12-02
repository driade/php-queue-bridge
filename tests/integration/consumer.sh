app="$tmp/consumer"
mkdir -p "$app"
cp -R tests/integration/consumer/. "$app/"
cp Cargo.lock "$app/Cargo.lock"
target="$PWD/target"
toolchain="+${DEMO_RUST_TOOLCHAIN:-nightly}"
if [[ ${DEMO_CONSUMER_PACKAGE:-0} == 1 ]]; then
    cargo "$toolchain" package --workspace --locked --offline --allow-dirty
    cargo "$toolchain" metadata --locked --offline --no-deps --format-version 1 | php -r '
        $metadata = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
        foreach ($metadata["packages"] as $package) {
            echo $package["name"], " ", $package["version"], PHP_EOL;
        }
    ' >"$tmp/crates.txt"

    declare -a cargo_patches=()
    while read -r name version; do
        directory="$name-$version"
        archive="$target/package/$directory.crate"
        tar -tzf "$archive" >"$tmp/$name.entries"
        if grep -Ev "^$directory/(src/[^/]+\.rs|examples/[^/]+\.rs|Cargo\.toml(\.orig)?|Cargo\.lock|README\.md|LICENSE|\.cargo_vcs_info\.json)$" "$tmp/$name.entries"; then
            echo "Unexpected files in $archive" >&2
            exit 1
        fi
        tar -xzf "$archive" -C "$tmp"
        cargo_patches+=("$name = { path = \"../$directory\" }")
        if [[ $name == php-queue-bridge ]]; then
            php -r '
                $manifest = $argv[1];
                $text = file_get_contents($manifest);
                $text = str_replace("{ path = \"../bridge\" }", "\"=".$argv[2]."\"", $text, $count);
                if ($count !== 1 || file_put_contents($manifest, $text) === false) exit(1);
            ' "$app/Cargo.toml" "$version"
        fi
    done <"$tmp/crates.txt"
    {
        printf '\n[patch.crates-io]\n'
        printf '%s\n' "${cargo_patches[@]}"
    } >>"$app/Cargo.toml"
else
    ln -s "$PWD" "$tmp/bridge"
fi
(
    cd "$app"
    CARGO_TARGET_DIR="$target" cargo "$toolchain" build --offline
)
worker="$target/debug/queue-consumer-demo"

run_consumer() {
    (cd "$app" && "$worker" "$@")
}

uuid_at_head() {
    "${cli[@]}" lindex "$key" 0 | php -r '
        $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
        echo $job["uuid"];
    '
}

"${cli[@]}" lpop "$key" >/dev/null
"${cli[@]}" lpop "$key:notify" >/dev/null
php tests/integration/php/dispatch.php schema-v1
php_uuid=$(uuid_at_head)
[[ -n "$php_uuid" ]]
run_consumer queue:work entrada-php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/consumer.log"
grep -Fxq "app externa recibió 41 $php_uuid" "$tmp/consumer.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]

php tests/integration/php/dispatch.php replay
replay_uuid=$(uuid_at_head)
[[ -n "$replay_uuid" ]]
run_consumer queue:work entrada-php --max-time=15 --stop-when-empty 2>&1 | tee "$tmp/consumer-rejected.log"
grep -Fq 'el esquema de la app externa aún no admite esta versión' "$tmp/consumer-rejected.log"
[[ $("${cli[@]}" llen "$key:rust-rejected") == 1 ]]
[[ $("${cli[@]}" llen "$key") == 0 ]]
CONSUMER_SCHEMA_READY=1 run_consumer jobs:replay-php "$replay_uuid"
[[ $("${cli[@]}" llen "$key:rust-rejected") == 0 ]]
[[ $("${cli[@]}" llen "$key") == 1 ]]
CONSUMER_SCHEMA_READY=1 run_consumer queue:work entrada-php --max-time=15 --stop-when-empty \
    2>&1 | tee "$tmp/consumer-replayed.log"
grep -Fxq "app externa recuperó 42 $replay_uuid intento 2" "$tmp/consumer-replayed.log"
[[ $("${cli[@]}" llen "$key") == 0 ]]
[[ $("${cli[@]}" llen "$key:notify") == 0 ]]
[[ $("${cli[@]}" zcard "$key:reserved") == 0 ]]
[[ $("${cli[@]}" llen "$key:rust-failed") == 0 ]]
