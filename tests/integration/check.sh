#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

case "${DEMO_LARAVEL_VERSION:-13}" in
    10|11|12) php_dir="tests/integration/php/v${DEMO_LARAVEL_VERSION}" ;;
    13) php_dir=tests/integration/php ;;
    *) echo "Unsupported DEMO_LARAVEL_VERSION: $DEMO_LARAVEL_VERSION" >&2; exit 2 ;;
esac
export DEMO_PHP_AUTOLOAD="$PWD/$php_dir/vendor/autoload.php"

if [[ $# == 0 ]]; then
    composer --working-dir="$php_dir" install --no-interaction
    cargo "+${DEMO_RUST_TOOLCHAIN:-nightly}" build --locked --example integration-worker
    for test in translation expired delayed missing roundtrip wire legacy schema eloquent-collection concurrent replay consumer reservations blocking; do
        printf '\n--- %s ---\n' "$test"
        bash tests/integration/check.sh "$test" --built
    done
    exit 0
fi

case "$1" in
    translation|expired|delayed|missing|roundtrip|wire|legacy|schema|eloquent-collection|concurrent|replay|consumer|reservations|blocking) test=$1 ;;
    *) echo "Unknown integration case: $1" >&2; exit 2 ;;
esac

if [[ ${2:-} != --built ]]; then
    composer --working-dir="$php_dir" install --no-interaction
    cargo "+${DEMO_RUST_TOOLCHAIN:-nightly}" build --locked --example integration-worker
fi

tmp=$(mktemp -d)
port=${DEMO_REDIS_PORT:-16389}
redis-server --bind 127.0.0.1 --port "$port" --save "" --appendonly no --dir "$tmp" >"$tmp/redis.log" 2>&1 &
redis_pid=$!
cleanup() {
    if [[ -n ${first_worker_pid:-} ]]; then
        kill "$first_worker_pid" 2>/dev/null || true
        wait "$first_worker_pid" 2>/dev/null || true
    fi
    if [[ -n ${second_worker_pid:-} ]]; then
        kill "$second_worker_pid" 2>/dev/null || true
        wait "$second_worker_pid" 2>/dev/null || true
    fi
    kill "$redis_pid" 2>/dev/null || true
    wait "$redis_pid" 2>/dev/null || true
    rm -rf "$tmp"
}
trap cleanup EXIT
export DB_CONNECTION=sqlite
export DB_DATABASE="$tmp/pedidos.sqlite"
export DEMO_TENANT_DB="$tmp/tenant.sqlite"
touch "$DB_DATABASE" "$DEMO_TENANT_DB"
export DATABASE_URL="sqlite://$DB_DATABASE"
export PHP_REDIS_URL="redis://127.0.0.1:$port"
export PHP_REDIS_PREFIX="php-rust-demo:"
cli=(redis-cli --raw -p "$port")
for _ in {1..50}; do
    kill -0 "$redis_pid"
    if [[ $("${cli[@]}" ping 2>/dev/null) == PONG ]] && grep -q 'Ready to accept connections' "$tmp/redis.log"; then
        break
    fi
    sleep 0.1
done
grep -q 'Ready to accept connections' "$tmp/redis.log"

key="${PHP_REDIS_PREFIX}queues:miniaturas"
redis_id=$(php tests/integration/php/dispatch.php)
[[ -n "$redis_id" && $("${cli[@]}" llen "$key") == 1 ]]
"${cli[@]}" lindex "$key" 0 >"$tmp/job.json"
uuid=$("${cli[@]}" lindex "$key" 0 | php -r '
    $job = json_decode(stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    if ($job["id"] !== $argv[1] || !str_contains($job["data"]["command"], "imagenId")) {
        exit(1);
    }
    echo $job["uuid"];
' "$redis_id")

source "tests/integration/$test.sh"
