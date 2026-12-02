use std::collections::BTreeMap;
use std::io;
use std::process::ExitCode;

use laravel::config::queue::{ConnectionConfig, FailedJobs, Queue};
use laravel::queue::{Attempt, job};
use php_queue_bridge::{FromPhpJob, FromPhpValue, PhpRedis};

#[derive(Clone, serde::Serialize, serde::Deserialize, FromPhpValue)]
#[php_job(class = r"App\Jobs\Dimensiones")]
#[serde(rename_all = "camelCase")]
struct Dimensiones {
    #[php_job(field = "w")]
    #[serde(rename = "width")]
    ancho: u32,
    #[php_job(field = "h")]
    alto_px: u32,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, FromPhpValue)]
#[php_job(class = r"App\Jobs\Precio")]
struct Precio {
    importe: String,
    moneda: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct PedidoSnapshot {
    id: i64,
    estado: String,
}

impl FromPhpValue for PedidoSnapshot {
    fn convert(value: &php_queue_bridge::PhpValue) -> Result<serde_json::Value, String> {
        php_queue_bridge::converters::eloquent_attributes(value, r"App\Jobs\Pedido")
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize, FromPhpValue)]
#[php_job(class = r"App\Jobs\ContextoPedido")]
struct ContextoPedido {
    pedido: PedidoSnapshot,
}

fn calidad(value: &php_queue_bridge::PhpValue) -> Result<serde_json::Value, String> {
    match php_queue_bridge::converters::enum_case(value, r"App\Jobs\Calidad")? {
        "Alta" => Ok(serde_json::json!("high")),
        case => Err(format!("calidad no registrada: {case}")),
    }
}

fn destino(value: &php_queue_bridge::PhpValue) -> Result<serde_json::Value, String> {
    php_queue_bridge::converters::enum_case(value, r"App\Jobs\Destino")
        .map(|case| serde_json::json!(case))
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Medicion {
    Finita(f64),
    Especial(String),
}

impl FromPhpValue for Medicion {
    fn convert(value: &php_queue_bridge::PhpValue) -> Result<serde_json::Value, String> {
        php_queue_bridge::converters::float_or_special(value)
    }
}

fn nota_por_defecto() -> Option<String> {
    Some("ausente".into())
}
fn version_por_defecto() -> String {
    "rust-default".into()
}

#[laravel::model::model(connection = "sqlite")]
struct Pedido {
    pub id: i64,
    pub estado: String,
    #[has_many]
    pub lineas: laravel::model::HasMany<Linea>,
}

#[laravel::model::model(connection = "sqlite")]
struct Linea {
    pub id: i64,
    pub pedido_id: i64,
    pub nombre: String,
    #[belongs_to]
    pub pedido: laravel::model::BelongsTo<Pedido>,
}

async fn cargar_pedido(pedido: &mut Pedido, relaciones: &[String]) -> laravel::Result<()> {
    for relacion in relaciones {
        if relacion != "lineas" {
            return Err(laravel::Error::new(
                500u16,
                io::Error::other("relación desconocida"),
            ));
        }
        pedido.load_missing(Pedido::lineas).await?;
    }
    Ok(())
}

#[laravel::model::model(table = "pedidos", connection = "tenant")]
struct PedidoTenant {
    pub id: String,
    pub estado: String,
}

#[derive(FromPhpJob)]
#[php_job(class = r"App\Jobs\GenerarMiniatura")]
struct GenerarMiniatura {
    #[php_job(field = "imagenId")]
    #[serde(rename = "image")]
    imagen_id: u64,
    opciones: serde_json::Value,
    etiquetas: BTreeMap<String, String>,
    dimensiones: Dimensiones,
    referencias: Vec<u8>,
    objetos: Vec<Dimensiones>,
    #[php_job(field = "pedidosEnArray")]
    pedidos_en_array: Vec<PedidoSnapshot>,
    contexto: ContextoPedido,
    #[php_job(with = php_queue_bridge::converters::datetime)]
    fecha: serde_json::Value,
    #[php_job(field = "fechaCarbon", with = php_queue_bridge::converters::datetime)]
    fecha_carbon: serde_json::Value,
    #[php_job(with = calidad)]
    calidad: String,
    #[php_job(with = destino)]
    destino: String,
    precio: Precio,
    mediciones: Vec<Medicion>,
    #[serde(default = "nota_por_defecto")]
    nota: Option<String>,
    #[serde(default = "version_por_defecto")]
    version: String,
    #[php_job(model = r"App\Jobs\Pedido", connection = "sqlite", load = cargar_pedido)]
    pedido: Pedido,
    #[php_job(
        field = "pedidoTenant",
        model = r"App\Jobs\PedidoTenant",
        connection = "tenant"
    )]
    pedido_tenant: PedidoTenant,
    #[php_job(model = r"App\Jobs\Pedido", connection = "sqlite", load = cargar_pedidos)]
    pedidos: Vec<Pedido>,
    #[php_job(model = r"App\Jobs\Pedido", connection = "sqlite")]
    vacios: Vec<Pedido>,
}

#[job(tries = 2, fail_when_missing_models)]
impl GenerarMiniatura {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        if self.opciones != serde_json::json!({"formatos": ["webp", "avif"], "publica": false}) {
            return Err(laravel::Error::new(
                500u16,
                io::Error::other("opciones incorrectas"),
            ));
        }
        if self.fecha
            != serde_json::json!({"date": "2026-03-29 01:23:45.123456", "timezone": "Europe/Madrid", "timezone_type": 3})
            || self.fecha_carbon
                != serde_json::json!({"date": "2026-03-29 03:23:45.654321", "timezone": "+02:00", "timezone_type": 1})
            || self.calidad != "high"
            || self.destino != "CDN"
            || self.precio.importe != "1234.5600"
            || self.precio.moneda != "EUR"
            || self.nota.is_some()
            || self.version != "rust-default"
            || !matches!(self.mediciones.as_slice(), [Medicion::Especial(a), Medicion::Especial(b), Medicion::Especial(c), Medicion::Finita(d)] if a == "INF" && b == "-INF" && c == "NAN" && *d == 0.125)
        {
            return Err(laravel::Error::new(
                500u16,
                io::Error::other("tipos PHP incorrectos"),
            ));
        }
        if !self.etiquetas.is_empty()
            || self.dimensiones.ancho != 320
            || self.dimensiones.alto_px != 240
            || self.referencias != [7, 7]
            || self
                .objetos
                .iter()
                .map(|d| (d.ancho, d.alto_px))
                .collect::<Vec<_>>()
                != [(320, 240), (320, 240), (160, 120), (160, 120)]
            || !matches!(self.pedidos_en_array.as_slice(), [pedido] if pedido.id == 42 && pedido.estado == "original")
            || self.contexto.pedido.id != 42
            || self.contexto.pedido.estado != "original"
            || self.pedido.id != 42
            || !self.vacios.is_empty()
            || self
                .pedido
                .lineas
                .first()
                .map(|linea| linea.nombre.as_str())
                != Some("actualizada")
            || self
                .pedidos
                .first()
                .and_then(|pedido| pedido.lineas.first())
                .map(|linea| linea.nombre.as_str())
                != Some("actualizada")
            || self.pedido.estado != "actualizado"
            || self.pedido_tenant.id != "c50dd15d-9f4e-4ab5-83da-5de822b22123"
            || self.pedido_tenant.estado != "tenant-actualizado"
            || !matches!(self.pedidos.as_slice(), [pedido] if pedido.id == 42 && pedido.estado == "actualizado")
        {
            return Err(laravel::Error::new(
                500u16,
                io::Error::other("DTO o modelo incorrecto"),
            ));
        }
        println!(
            "handler Rust recibió {} {} intento {}",
            self.imagen_id,
            attempt.id(),
            attempt.number()
        );
        if let Some(gate) = std::env::var_os("DEMO_COMPLETION_GATE") {
            use laravel::time::ToSpan;

            let gate = std::path::Path::new(&gate);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            while !gate.exists() {
                if std::time::Instant::now() >= deadline {
                    return Err(laravel::Error::new(
                        500u16,
                        io::Error::other("gate timeout"),
                    ));
                }
                laravel::task::sleep(25.milliseconds()).await;
            }
        } else if attempt.number() == 1 {
            return Err(laravel::Error::new(
                500u16,
                io::Error::other("fallo deliberado"),
            ));
        }
        println!("miniatura {} completada", self.imagen_id);
        Ok(())
    }
}

#[derive(laravel::queue::Queueable, FromPhpJob)]
#[php_job(class = r"App\Jobs\DatosBinarios")]
struct DatosBinarios {
    bytes: String,
}

#[job]
impl DatosBinarios {
    async fn handle(self) -> laravel::Result<()> {
        let bytes = php_queue_bridge::converters::decode_base64(&self.bytes)
            .map_err(|error| laravel::Error::new(500u16, io::Error::other(error)))?;
        if bytes != [0, 255] {
            return Err(laravel::Error::new(
                500u16,
                io::Error::other("bytes incorrectos"),
            ));
        }
        println!("Rust recuperó los bytes 00ff");
        Ok(())
    }
}

fn formato_heredado(value: &php_queue_bridge::PhpValue) -> Result<serde_json::Value, String> {
    let php_queue_bridge::PhpValue::Custom { class, data } = value else {
        return Err("se esperaba un objeto PHP Serializable".into());
    };
    if class != r"App\Jobs\FormatoHeredado" {
        return Err(format!("clase Serializable inesperada: {class}"));
    }
    let id = std::str::from_utf8(data)
        .map_err(|error| error.to_string())?
        .strip_prefix("v1:")
        .ok_or("versión del formato heredado desconocida")?
        .parse::<u64>()
        .map_err(|error| error.to_string())?;
    Ok(serde_json::json!(id))
}

#[derive(laravel::queue::Queueable, FromPhpJob)]
#[php_job(class = r"App\Jobs\DatosHeredados")]
struct DatosHeredados {
    #[php_job(with = formato_heredado)]
    datos: u64,
}

#[job]
impl DatosHeredados {
    async fn handle(self) -> laravel::Result<()> {
        println!("Rust recuperó el valor heredado {}", self.datos);
        Ok(())
    }
}

fn calidad_por_defecto() -> Option<String> {
    Some("estándar".into())
}

#[derive(laravel::queue::Queueable, FromPhpJob)]
#[php_job(class = r"App\Jobs\EsquemaMiniatura")]
struct EsquemaMiniatura {
    #[php_job(field = "idImagen", alias = "imagenId")]
    imagen: u64,
    #[serde(default = "calidad_por_defecto")]
    calidad: Option<String>,
}

#[job]
impl EsquemaMiniatura {
    async fn handle(self) -> laravel::Result<()> {
        println!(
            "esquema {} calidad {}",
            self.imagen,
            self.calidad.as_deref().unwrap_or("null")
        );
        Ok(())
    }
}

async fn cargar_pedidos(pedidos: &mut Vec<Pedido>, relaciones: &[String]) -> laravel::Result<()> {
    use laravel::model::{ModelList, Relation};
    for relacion in relaciones {
        match relacion.as_str() {
            "lineas" => pedidos.load_missing(Pedido::lineas).await?,
            "lineas.pedido" => {
                pedidos
                    .load_missing(Pedido::lineas.with(Linea::pedido))
                    .await?
            }
            _ => {
                return Err(laravel::Error::new(
                    500u16,
                    io::Error::other("relación desconocida"),
                ));
            }
        }
    }
    Ok(())
}

#[derive(FromPhpJob)]
#[php_job(class = r"App\Jobs\RestaurarColeccion")]
struct RestaurarColeccion {
    #[php_job(
        model = r"App\Jobs\Pedido",
        model_alias = "pedido",
        connection = "sqlite",
        load = cargar_pedidos
    )]
    pedidos: Vec<Pedido>,
}

#[job]
impl RestaurarColeccion {
    async fn handle(self) -> laravel::Result<()> {
        let ids = self
            .pedidos
            .iter()
            .map(|pedido| pedido.id)
            .collect::<Vec<_>>();
        let nested = self
            .pedidos
            .first()
            .and_then(|pedido| pedido.lineas.first())
            .and_then(|linea| linea.pedido.try_loaded())
            .map(|pedido| (pedido.id, pedido.estado.as_str()));
        if ids != [43, 42] || nested != Some((43, "posterior-43")) {
            return Err(laravel::Error::new(
                500u16,
                io::Error::other(format!(
                    "colección o relación anidada incorrecta: {ids:?}, {nested:?}"
                )),
            ));
        }
        println!("colección Eloquent 43,42; relación anidada posterior-43");
        Ok(())
    }
}

fn formato_recuperable(value: &php_queue_bridge::PhpValue) -> Result<serde_json::Value, String> {
    if std::env::var_os("DEMO_REPLAY_SCHEMA_READY").is_none() {
        return Err("versión del formato pendiente de habilitar".into());
    }
    u64::convert(value)
}

#[derive(laravel::queue::Queueable, FromPhpJob)]
#[php_job(class = r"App\Jobs\ReprocesarMiniatura")]
struct ReprocesarMiniatura {
    #[php_job(with = formato_recuperable)]
    imagen: u64,
}

#[job(tries = 4)]
impl ReprocesarMiniatura {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        let written = laravel::db::table("demo_replay_effects")
            .insert_or_ignore(laravel::db::values! {
                uuid: attempt.id().to_string(),
                imagen: self.imagen,
            })
            .await?;
        println!(
            "replay {} intento {} efectos nuevos {}",
            attempt.id(),
            attempt.number(),
            written
        );
        Ok(())
    }
}

async fn connect_php_redis() -> laravel::Result<PhpRedis> {
    let url = std::env::var("PHP_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".into());
    let prefix = std::env::var("PHP_REDIS_PREFIX").unwrap_or_default();
    let driver = PhpRedis::connect(&url, prefix).await?;
    Ok(
        match std::env::var("DEMO_BLOCK_FOR")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
        {
            Some(seconds) => driver.with_block_for(std::time::Duration::from_secs(seconds)),
            None => driver,
        },
    )
}

#[derive(clap::Parser)]
#[command(name = "php-queue:empty-reserve")]
struct EmptyReserve;

#[laravel::console::command]
impl EmptyReserve {
    async fn handle(self) -> laravel::Result<()> {
        use laravel::queue::Driver;
        let driver = connect_php_redis()
            .await?
            .with_block_for(std::time::Duration::from_secs(2));
        let start = std::time::Instant::now();
        assert!(driver.reserve(&["empty-probe".into()]).await?.is_none());
        assert!(start.elapsed() >= std::time::Duration::from_secs(2));
        println!("Empty reservation completed without a response timeout");
        Ok(())
    }
}

#[derive(clap::Parser)]
#[command(name = "php-queue:replay")]
struct ReplayRejected {
    queue: String,
    index: u32,
    uuid: laravel::queue::JobId,
}

#[laravel::console::command]
impl ReplayRejected {
    async fn handle(self) -> laravel::Result<()> {
        if !connect_php_redis()
            .await?
            .replay_rejected(&self.queue, self.index, self.uuid)
            .await?
        {
            return Err(laravel::Error::new(
                409u16,
                io::Error::other("la entrada rechazada cambió o desapareció"),
            ));
        }
        println!("reenviado {}", self.uuid);
        Ok(())
    }
}

#[derive(laravel::queue::Queueable, FromPhpJob)]
#[php_job(class = r"App\Jobs\BlockingProbe")]
struct BlockingProbe {
    label: String,
}

#[job]
impl BlockingProbe {
    async fn handle(self, attempt: &Attempt) {
        println!(
            "blocking probe {} {} {}",
            self.label,
            attempt.queue(),
            attempt.id()
        );
    }
}

fn main() -> ExitCode {
    laravel::Application::configure()
        .with_config(|config, env| {
            let mut queue = Queue::from_env(env);
            queue.add_connection(
                "php",
                ConnectionConfig::custom("php-redis").queue("miniaturas"),
            );
            queue.failed = FailedJobs::Discard;
            config.queue = queue;
            if let Some(path) = env.get::<String>("DEMO_TENANT_DB") {
                config.database.add_connection(
                    "tenant",
                    laravel::config::database::ConnectionConfig::new(format!("sqlite://{path}")),
                );
            }
        })
        .with_services(|app| {
            app.queue().extend("php-redis", |_, _| connect_php_redis());
        })
        .with_commands(|commands, _| {
            commands.add::<ReplayRejected>();
            commands.add::<EmptyReserve>();
        })
        .run()
}
