#[cfg(feature = "desktop")]
mod desktop;
fn main() -> anyhow::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [mode, addr, file] if mode == "server" => wyrmchime::server::run(addr, file),
        #[cfg(feature = "desktop")]
        [] => desktop::open(),
        _ => anyhow::bail!("wyrmchime server 0.0.0.0:7443 einladung.wc"),
    }
}
