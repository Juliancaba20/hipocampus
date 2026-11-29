// En Windows no se abre una consola junto a la ventana.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `--version` muestra el número y sale (la compilación lo usa para comprobar que coincide con la etiqueta).
    if std::env::args().skip(1).any(|a| a == "--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // Tras actualizarse solo, el programa anterior todavía se está cerrando. Mientras siga abierto, esta
    // copia se cerraría sola creyéndose una segunda instancia: se le da tiempo antes de arrancar.
    if std::env::args().skip(1).any(|a| a == "--actualizado") {
        std::thread::sleep(std::time::Duration::from_millis(3000));
    }
    teclado_lib::run();
}
