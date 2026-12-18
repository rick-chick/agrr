//! P6 `agrr-server` binary entrypoint.

fn main() {
    let runtime = agrr_server::blocking::build_multi_thread_runtime().expect("http runtime");
    runtime.block_on(async {
        agrr_adapters_gcs::preload_blocking_http_client();
        agrr_server::run_http_server().await;
    });
}
