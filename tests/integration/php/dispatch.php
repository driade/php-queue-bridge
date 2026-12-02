<?php

namespace App\Jobs;

require getenv('DEMO_PHP_AUTOLOAD') ?: __DIR__.'/vendor/autoload.php';

enum Calidad: string
{
    case Alta = 'high';
}

enum Destino
{
    case CDN;
}

final class Precio
{
    public function __construct(public string $importe, public string $moneda) {}
}

final class Dimensiones
{
    public function __construct(public int $ancho, public int $alto) {}

    public function __serialize(): array
    {
        return ['w' => $this->ancho, 'h' => $this->alto];
    }

    public function __unserialize(array $data): void
    {
        $this->ancho = $data['w'];
        $this->alto = $data['h'];
    }
}

final class Linea extends \Illuminate\Database\Eloquent\Model
{
    protected $table = 'lineas';
    protected $connection = 'sqlite';
    public $timestamps = false;
    public function pedido()
    {
        return $this->belongsTo(Pedido::class, 'pedido_id');
    }

}

final class Pedido extends \Illuminate\Database\Eloquent\Model
{
    protected $table = 'pedidos';
    protected $connection = 'sqlite';
    public $timestamps = false;

    public function lineas()
    {
        return $this->hasMany(Linea::class, 'pedido_id');
    }
}

final class ContextoPedido
{
    public function __construct(public Pedido $pedido) {}
}

final class PedidoTenant extends \Illuminate\Database\Eloquent\Model
{
    protected $table = 'pedidos';
    protected $connection = 'tenant';
    protected $keyType = 'string';
    public $incrementing = false;
    public $timestamps = false;
}


use Illuminate\Bus\Dispatcher;
use Illuminate\Container\Container;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Queue\RedisQueue;
use Illuminate\Redis\RedisManager;
use Illuminate\Support\Facades\Facade;

final class BlockingProbe implements ShouldQueue
{
    use \Illuminate\Bus\Queueable;
    public function __construct(public string $label) {}
}

final class DatosHeredados implements ShouldQueue
{
    public function __construct(public FormatoHeredado $datos) {}
}

final class DatosBinarios implements ShouldQueue
{
    public function __construct(public string $bytes) {}
}

final class ReprocesarMiniatura implements ShouldQueue
{
    public function __construct(public int $imagen) {}
}

final class RestaurarColeccion implements ShouldQueue
{
    use \Illuminate\Queue\SerializesModels;

    public function __construct(public \Illuminate\Database\Eloquent\Collection $pedidos) {}
}

final class GenerarMiniatura implements ShouldQueue
{
    use \Illuminate\Queue\SerializesModels;

    public string $version = "v1";
    public array $referencias;
    public array $objetos;
    public array $pedidosEnArray;
    public ContextoPedido $contexto;

    public function __construct(
        private int $imagenId,
        public array $opciones,
        public array $etiquetas,
        public Dimensiones $dimensiones,
        public \DateTimeImmutable $fecha,
        public \Carbon\CarbonImmutable $fechaCarbon,
        public Calidad $calidad,
        public Destino $destino,
        public Precio $precio,
        public array $mediciones,
        public Pedido $pedido,
        public PedidoTenant $pedidoTenant,
        public \Illuminate\Database\Eloquent\Collection $pedidos,
        public \Illuminate\Database\Eloquent\Collection $vacios,
        public ?string $nota = "pendiente",
    ) {
        $valor = 7;
        $segundo = new Dimensiones(160, 120);
        $this->referencias = [&$valor, &$valor];
        $this->objetos = [$dimensiones, $dimensiones, $segundo, $segundo];
        $this->pedidosEnArray = [$pedido];
        $this->contexto = new ContextoPedido($pedido);
    }

    public function handle(): void
    {
        if ($this->imagenId !== 42
            || $this->opciones !== ['formatos' => ['webp', 'avif'], 'publica' => false]
            || $this->etiquetas !== []
            || $this->referencias !== [7, 7]
            || $this->objetos[0] !== $this->dimensiones
            || $this->objetos[2] !== $this->objetos[3]
            || $this->dimensiones->ancho !== 320
            || $this->dimensiones->alto !== 240
            || $this->pedidosEnArray[0]->estado !== 'original'
            || $this->contexto->pedido->estado !== 'original'
            || $this->pedido->estado !== 'actualizado'
            || $this->pedido->lineas->first()->nombre !== 'actualizada'
            || $this->pedidoTenant->estado !== 'tenant-actualizado'
            || $this->pedidos->first()->lineas->first()->nombre !== 'actualizada'
            || !$this->vacios->isEmpty()
        ) {
            throw new \RuntimeException('El handler de PHP recibió datos incorrectos');
        }
        echo "handler PHP completó {$this->imagenId}".PHP_EOL;
    }
}

$app = new Container;
Container::setInstance($app);
Facade::setFacadeApplication($app);
$redis = new RedisManager($app, 'predis', [
    'default' => ['url' => getenv('PHP_REDIS_URL') ?: 'redis://127.0.0.1:6379'],
    'options' => ['prefix' => getenv('PHP_REDIS_PREFIX') ?: ''],
]);
$queue = new RedisQueue($redis, 'miniaturas');
$queue->setContainer($app);
$dispatcher = new Dispatcher($app, fn () => $queue);
if (($argv[1] ?? null) === 'blocking-priority') {
    $dispatcher->dispatch((new BlockingProbe('low'))->onQueue('low'));
    $dispatcher->dispatch((new BlockingProbe('high'))->onQueue('high'));
    exit;
}
if (($argv[1] ?? null) === 'blocking-delayed') {
    $dispatcher->dispatch((new BlockingProbe('delayed'))->onQueue('high')->delay(2));
    exit;
}

if (($argv[1] ?? null) === 'schema-v1') {
    require __DIR__.'/EsquemaMiniatura-v1.php';
    $dispatcher->dispatch(new EsquemaMiniatura(41));
    exit;
}
if (($argv[1] ?? null) === 'schema-v2') {
    require __DIR__.'/EsquemaMiniatura-v2.php';
    $dispatcher->dispatch(new EsquemaMiniatura(42));
    $dispatcher->dispatch(new EsquemaMiniatura(43, null));
    $dispatcher->dispatch(new EsquemaMiniatura(44));
    $dispatcher->dispatch(new EsquemaMiniatura(45));
    exit;
}
if (($argv[1] ?? null) === 'wire') {
    $job = new DatosBinarios("\x00\xff");
    try {
        $dispatcher->dispatch($job);
        throw new \RuntimeException('Laravel aceptó bytes inválidos como UTF-8');
    } catch (\Illuminate\Queue\InvalidPayloadException $error) {
        if (json_last_error() !== JSON_ERROR_UTF8) {
            throw $error;
        }
    }
    echo "Laravel rechazó los bytes sin codificar".PHP_EOL;
    $dispatcher->dispatch(new DatosBinarios(base64_encode($job->bytes)));
    exit;
}
if (($argv[1] ?? null) === 'legacy') {
    // PHP deprecates this interface when a class omits __serialize().
    $previous = error_reporting(E_ALL & ~E_DEPRECATED);
    require __DIR__.'/FormatoHeredado.php';
    error_reporting($previous);
    $dispatcher->dispatch(new DatosHeredados(new FormatoHeredado(42)));
    exit;
}
$database = new \Illuminate\Database\Capsule\Manager;
$database->addConnection(['driver' => 'sqlite', 'database' => getenv('DB_DATABASE')], 'sqlite');
$database->addConnection(['driver' => 'sqlite', 'database' => getenv('DEMO_TENANT_DB')], 'tenant');
$database->bootEloquent();

if (($argv[1] ?? null) === 'consume') {
    $app->instance(\Illuminate\Contracts\Container\Container::class, $app);
    $app->instance(\Illuminate\Contracts\Bus\Dispatcher::class, $dispatcher);
    $expected = json_decode(file_get_contents($argv[2]), true, flags: JSON_THROW_ON_ERROR);
    $job = $queue->pop('miniaturas');
    if ($job === null
        || $job->uuid() !== $expected['uuid']
        || $job->getJobId() !== $expected['id']
        || $job->attempts() !== 2
        || $job->payload()['data']['command'] !== $expected['data']['command']
    ) {
        throw new \RuntimeException('PHP no recuperó la reserva original');
    }
    $job->fire();
    if (!$job->isDeleted()) {
        throw new \RuntimeException('PHP no confirmó el job');
    }
    exit;
}

$tenant = $database->getConnection('tenant');
$tenant->statement('CREATE TABLE IF NOT EXISTS pedidos (id TEXT PRIMARY KEY, estado TEXT NOT NULL)');
$tenantId = 'c50dd15d-9f4e-4ab5-83da-5de822b22123';
$tenant->table('pedidos')->insertOrIgnore(['id' => $tenantId, 'estado' => 'tenant-original']);

$connection = $database->getConnection('sqlite');
$connection->statement('CREATE TABLE IF NOT EXISTS pedidos (id INTEGER PRIMARY KEY, estado TEXT NOT NULL)');
$connection->table('pedidos')->insertOrIgnore(['id' => 42, 'estado' => 'original']);
$connection->statement('CREATE TABLE IF NOT EXISTS lineas (id INTEGER PRIMARY KEY, pedido_id INTEGER NOT NULL, nombre TEXT NOT NULL)');
$connection->table('lineas')->insertOrIgnore(['id' => 1, 'pedido_id' => 42, 'nombre' => 'original']);
if (($argv[1] ?? null) === 'replay') {
    $connection->statement('CREATE TABLE demo_replay_effects (uuid TEXT PRIMARY KEY, imagen INTEGER NOT NULL)');
    $dispatcher->dispatch(new ReprocesarMiniatura(42));
    exit;
}
if (($argv[1] ?? null) === 'eloquent-collection') {
    \Illuminate\Database\Eloquent\Relations\Relation::morphMap(['pedido' => Pedido::class]);
    if (method_exists(\Illuminate\Contracts\Database\ModelIdentifier::class, 'useMorphMap')) {
        \Illuminate\Contracts\Database\ModelIdentifier::useMorphMap();
    }
    $connection->table('pedidos')->insert([
        ['id' => 43, 'estado' => 'anterior-43'],
        ['id' => 44, 'estado' => 'eliminado'],
    ]);
    $connection->table('lineas')->insert(['id' => 2, 'pedido_id' => 43, 'nombre' => 'linea-43']);
    $connection->table('lineas')->insert(['id' => 3, 'pedido_id' => 44, 'nombre' => 'linea-44']);
    $pedidos = Pedido::with('lineas.pedido')->whereKey([42, 43, 44])->get()->keyBy('id');
    $ordered = new \Illuminate\Database\Eloquent\Collection([$pedidos[43], $pedidos[44], $pedidos[42]]);
    $dispatcher->dispatch(new RestaurarColeccion($ordered));
    $connection->table('pedidos')->where('id', 44)->delete();
    $connection->table('pedidos')->where('id', 43)->update(['estado' => 'posterior-43']);
    exit;
}
$job = new GenerarMiniatura(42, ['formatos' => ['webp', 'avif'], 'publica' => false], [],
    new Dimensiones(320, 240),
    new \DateTimeImmutable('2026-03-29 01:23:45.123456', new \DateTimeZone('Europe/Madrid')),
    new \Carbon\CarbonImmutable('2026-03-29T03:23:45.654321+02:00'),
    Calidad::Alta, Destino::CDN, new Precio('1234.5600', 'EUR'), [INF, -INF, NAN, 0.125],
    Pedido::with('lineas')->findOrFail(42), PedidoTenant::findOrFail($tenantId), Pedido::with('lineas')->whereKey([42])->get(), new \Illuminate\Database\Eloquent\Collection, null);
if (($argv[1] ?? null) === 'cycle') {
    $job->objetos[] = $job;
}
echo $dispatcher->dispatch($job).PHP_EOL;
$connection->table('pedidos')->where('id', 42)->update(['estado' => 'actualizado']);

$connection->table('lineas')->where('id', 1)->update(['nombre' => 'actualizada']);
$tenant->table('pedidos')->where('id', $tenantId)->update(['estado' => 'tenant-actualizado']);
