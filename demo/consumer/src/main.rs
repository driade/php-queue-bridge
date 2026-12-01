use std::io;
use std::process::ExitCode;

use laravel::config::queue::{ConnectionConfig, FailedJobs};
use laravel::queue::{Attempt, JobId, Queueable, job};
use laravel_php_queue::{FromPhpJob, FromPhpValue, JsonValue, PhpRedis, PhpValue};

#[derive(Queueable, FromPhpJob)]
#[php_job(class = r"App\Jobs\EsquemaMiniatura")]
struct Miniatura {
    #[php_job(field = "idImagen", alias = "imagenId")]
    imagen: u64,
}

#[job]
impl Miniatura {
    async fn handle(self, attempt: &Attempt) {
        println!("app externa recibió {} {}", self.imagen, attempt.id());
    }
}

fn convertir_imagen(value: &PhpValue) -> Result<JsonValue, String> {
    if std::env::var_os("CONSUMER_SCHEMA_READY").is_none() {
        return Err("el esquema de la app externa aún no admite esta versión".into());
    }
    u64::convert(value)
}

#[derive(Queueable, FromPhpJob)]
#[php_job(class = r"App\Jobs\ReprocesarMiniatura")]
struct MiniaturaRecuperada {
    #[php_job(with = convertir_imagen)]
    imagen: u64,
}

#[job(tries = 2)]
impl MiniaturaRecuperada {
    async fn handle(self, attempt: &Attempt) {
        println!(
            "app externa recuperó {} {} intento {}",
            self.imagen,
            attempt.id(),
            attempt.number()
        );
    }
}

async fn connect() -> laravel::Result<PhpRedis> {
    let url = std::env::var("PHP_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".into());
    let prefix = std::env::var("PHP_REDIS_PREFIX").unwrap_or_default();
    PhpRedis::connect(&url, prefix).await
}

#[derive(clap::Parser)]
#[command(name = "jobs:replay-php")]
struct Replay {
    uuid: JobId,
}

#[laravel::console::command]
impl Replay {
    async fn handle(self) -> laravel::Result<()> {
        if !connect()
            .await?
            .replay_rejected("miniaturas", 0, self.uuid)
            .await?
        {
            return Err(laravel::Error::new(
                409u16,
                io::Error::other("entrada rechazada no localizada"),
            ));
        }
        Ok(())
    }
}

fn main() -> ExitCode {
    laravel::Application::configure()
        .with_config(|config, _| {
            config.queue.add_connection(
                "entrada-php",
                ConnectionConfig::custom("bridge").queue("miniaturas"),
            );
            config.queue.failed = FailedJobs::Discard;
        })
        .with_services(|app| {
            app.queue().extend("bridge", |_, _| connect());
        })
        .with_commands(|commands, _| {
            commands.add::<Replay>();
        })
        .run()
}
