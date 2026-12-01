# Jobs de Laravel PHP en Laravel Rust

Este prototipo permite que el `queue:work` oficial de Laravel Rust 0.1.4
consuma directamente una cola Redis publicada por Laravel PHP. Trabaja sobre
los mensajes existentes y conserva la reserva de Redis al confirmar o reintentar
el job. El productor usa el dispatcher y el formato de Laravel PHP.

```rust
use laravel::queue::{Queueable, job};
use laravel_php_queue::FromPhpJob;

#[derive(Queueable, FromPhpJob)]
#[php_job(class = r"App\Jobs\GenerarMiniatura")]
struct GenerarMiniatura {
    #[php_job(field = "imagenId")]
    imagen_id: u64,
}

#[job(tries = 2)]
impl GenerarMiniatura {
    async fn handle(self) -> laravel::Result<()> {
        println!("Procesando imagen {}", self.imagen_id);
        Ok(())
    }
}
```

La macro registra la clase PHP y el nombre del job que Laravel Rust obtiene
de `#[job]`. Un campo con el mismo nombre en ambos lenguajes se mapea sin
atributo. El driver admite propiedades públicas, protegidas y privadas si
el nombre es inequívoco.

Consulta [el worker de ejemplo](examples/worker.rs) para registrar `PhpRedis`
como driver y configurar la conexión. La URL y el prefijo deben coincidir con
los del productor PHP. Usa una cola Redis dedicada a los jobs migrados.

## Prueba de extremo a extremo

Requiere PHP compatible con el Illuminate del lockfile, la extensión SQLite, Composer, Redis y una toolchain Rust reciente
(la prueba usa nightly). Ejecuta desde esta carpeta:

```sh
bash demo/check.sh
```

Cada caso arranca su propio Redis temporal en el puerto 16389
(configurable con `DEMO_REDIS_PORT`) y usa bases SQLite temporales.
Puedes ejecutar un caso por separado con `bash demo/check.sh <caso>`.

| Caso | Qué comprueba |
|---|---|
| `translation` | Conversión de DTO y Eloquent, aislamiento de la conexión del tenant, rechazo de mensajes incompatibles y reintento con el mismo UUID. |
| `expired` | Recuperación de una reserva expirada con el contador de intentos intacto. |
| `delayed` | Procesamiento de un mensaje cuando vence su retraso. |
| `missing` | Fallo y conservación del payload si falta un modelo obligatorio. |
| `roundtrip` | Rust libera el mensaje y Laravel PHP lo reserva, ejecuta y confirma. PHP coteja UUID, ID de Redis, contador de intentos y bytes de `data.command` con los originales. |
| `wire` | Laravel rechaza bytes sin UTF-8 y Rust recupera los bytes originales cuando PHP los envía en base64. |
| `legacy` | Laravel encola un objeto `Serializable` con etiqueta `C:` y un conversor Rust interpreta su formato. |
| `schema` | Un worker Rust procesa dos versiones del mismo job PHP, incluidos campos ausentes, `null` explícito y aliases en conflicto. |
| `eloquent-collection` | Restaura una colección en el orden de despacho, omite un modelo eliminado y carga una relación anidada con un alias de `morphMap`. |
| `concurrent` | El segundo worker procesa otro job mientras Redis conserva la reserva del primero. El primer job se ejecuta una sola vez. |

El [workflow de GitHub Actions](.github/workflows/integration.yml) ejecuta
la suite en cada push y pull request con PHP 8.4 y la nightly de Rust del
1 de diciembre de 2026. La matriz usa el mismo worker y dos lockfiles de
Composer, uno por rama de Laravel PHP. Cada caso arranca su propio Redis.

| Productor PHP | Versión de Illuminate verificada | Comando |
|---|---|---|
| Laravel 12 | 12.75.0 | \`DEMO_LARAVEL_VERSION=12 bash demo/check.sh\` |
| Laravel 13 | 13.45.0 | \`DEMO_LARAVEL_VERSION=13 bash demo/check.sh\` |

Los diez casos se ejecutan en ambas ramas. En particular, ambas versiones
fijadas pueden serializar un alias de \`morphMap\` y la prueba lo exige.
Por defecto, el script usa Laravel 13.

## Esquema de propiedades

Los campos escalares validan su tipo y rango. `Vec<T>` exige índices consecutivos.
`BTreeMap<K, V>` y `HashMap<K, V>` convierten el array PHP en un mapa, incluso
cuando está vacío. Los valores ausentes se dejan al mecanismo de defaults de
`Queueable`, y `Option<T>` admite un `null` explícito.

Para renombrar una propiedad PHP con mensajes antiguos todavía en cola,
declara `#[php_job(field = "idImagen", alias = "imagenId")]`. Puedes repetir
`alias` para aceptar más nombres antiguos. Si el mensaje trae varios
nombres, sus valores convertidos deben coincidir. Un conflicto conserva
el mensaje en `rust-rejected` y la cola sigue avanzando.

Para un DTO, deriva `FromPhpValue` en la estructura Rust y declara su clase
PHP con `#[php_job(class = "...")]`. Los DTOs pueden aparecer dentro de
listas y mapas. Para formatos propios usa `#[php_job(with = ruta::conversor)]`,
con una función que reciba `&PhpValue` y devuelva `Result<JsonValue, String>`.

La prueba `translation` incluye un `DateTimeImmutable`, un
`CarbonImmutable`, un enum con valor y otro sin valor, un importe decimal
como texto y los flotantes `INF`, `-INF` y `NAN`. También distingue un
`null` explícito de una propiedad omitida por `SerializesModels`.

- `converters::datetime` conserva la fecha local, la precisión y los datos
  de zona del objeto serializado. La aplicación puede interpretarlos
  según su contrato.
- `converters::enum_case` devuelve el nombre del caso tras validar la
  clase. Para un enum respaldado, traduce el caso al valor de negocio
  en el conversor de la aplicación.
- `converters::float_or_special` representa los flotantes especiales
  como cadenas etiquetadas y preserva los números finitos.
- Envía bytes que no sean UTF-8 con `base64_encode()` desde PHP.
  `converters::decode_base64` recupera los bytes en Rust.

Para un modelo o una colección de Eloquent usa `#[php_job(model = "...",
connection = "...")]` en el campo `Modelo`, `Option<Modelo>` o `Vec<Modelo>`.
El driver verifica la clase y coteja la conexión del `ModelIdentifier` con
la declarada en el modelo Rust. Si PHP serializa la conexión predeterminada
como `null`, omite `connection` y configura la base predeterminada
equivalente en Rust. Laravel Rust restaura las filas al ejecutar el job.
Si PHP usa `ModelIdentifier::useMorphMap()`, declara el alias admitido con
`model_alias = "pedido"` junto a la clase completa. El nombre con alias
pasa por la misma validación de conexión.
Configura la política de modelos ausentes mediante `#[job]`.

Si el campo necesita restaurar relaciones, declara `load = ruta::cargar`
y usa solo `#[derive(FromPhpJob)]` en el job. En este modo la macro genera
la implementación de `Queueable` y requiere que los campos implementen
`Clone` para el despacho nativo desde Rust. La función asíncrona recibe
el campo mutable y la lista de nombres que serializó Laravel PHP. Asocia
cada nombre que admita a un descriptor de relaciones tipado de Laravel Rust.
La macro ejecuta la función después de recuperar las filas y antes de
entregar el job al handler. El ejemplo usa `load_missing` para un modelo
individual y para una colección en lote.

Un modelo dentro de un array o DTO normalmente viaja como objeto completo:
`SerializesModels` convierte las propiedades directas del job. Usa
`converters::eloquent_attributes` para leer los atributos que estaban en
memoria al despachar y mapearlos a un DTO. La prueba compara ese estado
con el modelo directo, que se vuelve a leer de la base de datos.

Las referencias PHP compartidas se convierten en valores independientes
en Rust. Los ciclos quedan en `rust-rejected` con un diagnóstico. La
expansión se limita a 128 niveles y 16 MiB de datos copiados. Para un
objeto con `__serialize()`, el esquema mapea las claves que devuelve el
método. La prueba usa claves distintas de los nombres de las propiedades.

## Alcance actual

El ejemplo usa SQLite, una segunda conexión de tenant, claves enteras y
UUID, una relación y una colección vacía. La conexión de cada tipo Rust
es fija. Los filtros de carga de relaciones se definen en el callback
Rust. Los jobs cifrados, closures, cadenas y batches quedan fuera del
alcance. Las opciones del handler Rust gobiernan los reintentos, el
backoff y el timeout. Los objetos con el formato heredado `Serializable`
pueden declarar un conversor para `PhpValue::Custom` cuando el productor
puede incluir sus bytes en el payload JSON.

La conexión es de consumo. Los mensajes que no se pueden traducir se conservan
en `queues:<nombre>:rust-rejected` y los fallos definitivos en
`queues:<nombre>:rust-failed`, con el prefijo de Redis configurado.
