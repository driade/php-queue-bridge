use std::io;

use laravel::config::queue::{ConnectionConfig, FailedJobs};
use laravel::queue::{Queueable, job};
use php_queue_bridge::{FromPhpJob, PhpRedis};

#[derive(Queueable, FromPhpJob)]
#[php_job(class = r"App\Jobs\EsquemaMiniatura")]
struct Thumbnail {
    #[php_job(field = "imagenId")]
    image_id: u64,
}

#[job]
impl Thumbnail {
    async fn handle(self) {
        println!("Processing image {}", self.image_id);
    }
}

fn main() -> std::process::ExitCode {
    laravel::Application::configure()
        .with_config(|config, _| {
            config.queue.add_connection(
                "php",
                ConnectionConfig::custom("php-redis").queue("miniaturas"),
            );
            config.queue.failed = FailedJobs::Discard;
        })
        .with_services(|app| {
            app.queue().extend("php-redis", |_, _| async {
                let url = std::env::var("PHP_REDIS_URL").map_err(|error| {
                    laravel::Error::new(500u16, io::Error::other(format!("PHP_REDIS_URL: {error}")))
                })?;
                let prefix = std::env::var("PHP_REDIS_PREFIX").unwrap_or_default();
                PhpRedis::connect(&url, prefix).await
            });
        })
        .run()
}
