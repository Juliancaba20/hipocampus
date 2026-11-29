//! Actualización automática: la misma que tenían las versiones 1.5 a 1.8 (las de Python).
//!
//! - Pregunta a GitHub si hay un lanzamiento `teclado-v…` más nuevo que el instalado.
//! - Con un clic descarga el archivo del sistema, comprueba su tamaño y su huella SHA-256 (la que
//!   publica GitHub), reemplaza su propio archivo (el anterior queda como «.old» hasta que se borre)
//!   y se vuelve a abrir.
//! - En Mac solo abre la página de descarga (la aplicación no está firmada y no puede reemplazarse).
//! - Si la carpeta no permite escribir o algo falla, se abre la página de la versión en el navegador.
//!
//! Este archivo no usa nada de Tauri a propósito: así se prueba solo, con un servidor local que imita
//! a GitHub (ver las pruebas al final).
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const REPO: &str = "Juliancaba20/hipocampus";
/// Nombre del programa dentro del `.tar.gz` de Linux (y base de los archivos temporales).
pub const NOMBRE_APP: &str = "TecladoCientifico";
const ESPERA_RED: Duration = Duration::from_secs(15);
/// El programa pesa unos 15 MB: más que esto no es el programa.
const LIMITE_DESCARGA: u64 = 150 * 1024 * 1024;
const LIMITE_RESPUESTA: u64 = 4 * 1024 * 1024;
const PREFIJO_PAGINA: &str = "https://github.com/";

/// Datos de la versión nueva (se muestran en la interfaz y se usan para descargarla).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Info {
    pub version: String,
    pub url: String,
    pub tamano: Option<u64>,
    pub sha256: Option<String>,
    pub pagina: String,
}

/// Cómo viene empaquetado el programa en cada sistema.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paquete {
    /// Un `.exe` suelto (Windows).
    Exe,
    /// Un `.tar.gz` con el AppImage adentro (Linux).
    TarGz,
}

pub fn paquete_del_sistema() -> Option<Paquete> {
    if cfg!(target_os = "windows") {
        Some(Paquete::Exe)
    } else if cfg!(target_os = "linux") {
        Some(Paquete::TarGz)
    } else {
        None
    }
}

/// Nombre del archivo de la versión que corresponde a este sistema (el que publica la compilación).
pub fn archivo_del_sistema() -> Option<&'static str> {
    if cfg!(target_os = "windows") {
        Some("TecladoCientifico-Windows.exe")
    } else if cfg!(target_os = "macos") {
        Some("TecladoCientifico-Mac.zip")
    } else if cfg!(target_os = "linux") {
        Some("TecladoCientifico-Linux.tar.gz")
    } else {
        None
    }
}

pub fn url_versiones() -> String {
    format!("https://api.github.com/repos/{REPO}/releases?per_page=30")
}

// ---------------------------------------------------------------------------
// Versiones
// ---------------------------------------------------------------------------

/// «2.1.0» → [2, 1, 0]. Devuelve None si no es un número de versión.
pub fn version_a_tupla(texto: &str) -> Option<Vec<u64>> {
    let partes: Option<Vec<u64>> = texto.trim().split('.').map(|p| p.parse::<u64>().ok()).collect();
    partes.filter(|p| !p.is_empty())
}

/// ¿`candidata` es estrictamente más nueva que `actual`? Se completa con ceros: 2.1 es lo mismo que 2.1.0.
pub fn es_mas_nueva(candidata: &[u64], actual: &[u64]) -> bool {
    let largo = candidata.len().max(actual.len());
    for i in 0..largo {
        let a = candidata.get(i).copied().unwrap_or(0);
        let b = actual.get(i).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    false
}

/// Etiquetas de las versiones del teclado (el repositorio también publica otras cosas, como Anotomía):
/// «teclado-v2.1», «teclado-científico-v2.1»… Devuelve el número («2.1») o None.
pub fn version_de_etiqueta(etiqueta: &str) -> Option<String> {
    let t = etiqueta.to_lowercase();
    let resto = t.strip_prefix("teclado")?;
    let resto = resto
        .strip_prefix("-cientifico")
        .or_else(|| resto.strip_prefix("-científico"))
        .unwrap_or(resto);
    let numero = resto.strip_prefix("-v")?;
    let valido = !numero.is_empty()
        && numero.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    valido.then(|| numero.to_string())
}

/// Solo se aceptan descargas de github.com/<dueño>/<repositorio>/releases/download/…
/// (si algún día se renombra el repositorio, GitHub redirige y la dirección cambia de nombre).
pub fn descarga_valida(url: &str) -> bool {
    let Some(resto) = url.strip_prefix("https://github.com/") else { return false };
    let partes: Vec<&str> = resto.splitn(4, '/').collect();
    if partes.len() != 4 || partes[2] != "releases" || !partes[3].starts_with("download/") {
        return false;
    }
    [partes[0], partes[1]]
        .iter()
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-')))
}

/// Entre las publicaciones de GitHub, la versión del teclado más nueva que `actual` que tenga el archivo.
pub fn elegir_version(
    publicaciones: &Value,
    archivo: &str,
    actual: &str,
    valida: &dyn Fn(&str) -> bool,
) -> Option<Info> {
    let actual = version_a_tupla(actual)?;
    let mut mejor: Option<(Vec<u64>, Info)> = None;
    for publicacion in publicaciones.as_array()? {
        let Some(obj) = publicacion.as_object() else { continue };
        let marcada = |clave: &str| obj.get(clave).and_then(Value::as_bool).unwrap_or(false);
        if marcada("draft") || marcada("prerelease") {
            continue;
        }
        let Some(numero) = obj.get("tag_name").and_then(Value::as_str).and_then(version_de_etiqueta) else {
            continue;
        };
        let Some(tupla) = version_a_tupla(&numero) else { continue };
        if !es_mas_nueva(&tupla, &actual) {
            continue;
        }
        if let Some((mejor_tupla, _)) = &mejor {
            if !es_mas_nueva(&tupla, mejor_tupla) {
                continue;
            }
        }
        for activo in obj.get("assets").and_then(Value::as_array).into_iter().flatten() {
            let url = activo.get("browser_download_url").and_then(Value::as_str).unwrap_or("");
            let subido = activo.get("state").and_then(Value::as_str).unwrap_or("uploaded") == "uploaded";
            if activo.get("name").and_then(Value::as_str) == Some(archivo) && subido && valida(url) {
                let huella = activo
                    .get("digest")
                    .and_then(Value::as_str)
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .map(str::to_lowercase);
                let pagina = obj
                    .get("html_url")
                    .and_then(Value::as_str)
                    .filter(|p| p.starts_with(PREFIJO_PAGINA))
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("https://github.com/{REPO}/releases"));
                mejor = Some((
                    tupla.clone(),
                    Info {
                        version: numero.clone(),
                        url: url.to_string(),
                        tamano: activo.get("size").and_then(Value::as_u64),
                        sha256: huella,
                        pagina,
                    },
                ));
                break;
            }
        }
    }
    mejor.map(|(_, info)| info)
}

// ---------------------------------------------------------------------------
// Red
// ---------------------------------------------------------------------------

fn agente(version_actual: &str) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(ESPERA_RED)
        .timeout_read(ESPERA_RED)
        .timeout_write(ESPERA_RED)
        .user_agent(&format!("TecladoCientifico/{version_actual}"))
        .build()
}

/// Pregunta a `url` (la API de GitHub) si hay una versión nueva.
pub fn consultar_en(
    url: &str,
    archivo: &str,
    version_actual: &str,
    valida: &dyn Fn(&str) -> bool,
) -> Result<Option<Info>, String> {
    let respuesta = agente(version_actual)
        .get(url)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("no se pudo consultar: {e}"))?;
    let mut cuerpo = String::new();
    respuesta
        .into_reader()
        .take(LIMITE_RESPUESTA)
        .read_to_string(&mut cuerpo)
        .map_err(|e| format!("respuesta ilegible: {e}"))?;
    let json: Value = serde_json::from_str(&cuerpo).map_err(|e| format!("respuesta inválida: {e}"))?;
    Ok(elegir_version(&json, archivo, version_actual, valida))
}

/// Consulta a GitHub. `Ok(None)` = ya está al día (o este sistema no tiene archivo de actualización).
pub fn consultar(version_actual: &str) -> Result<Option<Info>, String> {
    let Some(archivo) = archivo_del_sistema() else { return Ok(None) };
    consultar_en(&url_versiones(), archivo, version_actual, &descarga_valida)
}

// ---------------------------------------------------------------------------
// Descarga, comprobación y reemplazo
// ---------------------------------------------------------------------------

fn nombre_temporal(carpeta: &Path, sufijo: &str) -> PathBuf {
    let ns = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    carpeta.join(format!("{NOMBRE_APP}-{}-{ns}.{sufijo}", std::process::id()))
}

/// Descarga `url` en `destino`; devuelve (bytes, SHA-256 en hexadecimal).
fn bajar_a_archivo(agente: &ureq::Agent, url: &str, destino: &Path) -> Result<(u64, String), String> {
    let respuesta = agente.get(url).call().map_err(|e| format!("no se pudo descargar: {e}"))?;
    let mut entrada = respuesta.into_reader();
    let mut salida = File::create_new(destino).map_err(|e| format!("no se pudo crear el archivo: {e}"))?;
    let mut huella = Sha256::new();
    let mut total: u64 = 0;
    let mut bufer = vec![0u8; 256 * 1024];
    loop {
        let n = entrada.read(&mut bufer).map_err(|e| format!("se cortó la descarga: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > LIMITE_DESCARGA {
            return Err("el archivo descargado es demasiado grande".into());
        }
        huella.update(&bufer[..n]);
        salida.write_all(&bufer[..n]).map_err(|e| format!("no se pudo guardar: {e}"))?;
    }
    salida.flush().map_err(|e| format!("no se pudo guardar: {e}"))?;
    Ok((total, format!("{:x}", huella.finalize())))
}

#[cfg(unix)]
fn hacer_ejecutable(ruta: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(ruta, fs::Permissions::from_mode(0o755))
}
#[cfg(not(unix))]
fn hacer_ejecutable(_ruta: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Saca del `.tar.gz` el archivo llamado `TecladoCientifico` y lo deja en `destino`.
fn extraer_programa(paquete: &Path, destino: &Path) -> Result<(), String> {
    let archivo = File::open(paquete).map_err(|e| format!("no se pudo abrir el paquete: {e}"))?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archivo));
    for entrada in tar.entries().map_err(|e| format!("paquete ilegible: {e}"))? {
        let mut entrada = entrada.map_err(|e| format!("paquete ilegible: {e}"))?;
        if !entrada.header().entry_type().is_file() {
            continue;
        }
        let es_programa = entrada
            .path()
            .ok()
            .and_then(|p| p.file_name().and_then(|n| n.to_str()).map(|n| n == NOMBRE_APP))
            .unwrap_or(false);
        if !es_programa {
            continue;
        }
        let mut salida = File::create_new(destino).map_err(|e| format!("no se pudo crear el archivo: {e}"))?;
        let copiados = std::io::copy(&mut (&mut entrada).take(LIMITE_DESCARGA + 1), &mut salida)
            .map_err(|e| format!("no se pudo extraer: {e}"))?;
        if copiados > LIMITE_DESCARGA {
            return Err("el programa del paquete es demasiado grande".into());
        }
        salida.flush().map_err(|e| format!("no se pudo extraer: {e}"))?;
        hacer_ejecutable(destino).map_err(|e| format!("no se pudo dar permiso de ejecución: {e}"))?;
        return Ok(());
    }
    Err("el paquete no contiene el programa".into())
}

fn descargar_interno(
    info: &Info,
    carpeta: &Path,
    paquete: Paquete,
    version_actual: &str,
    valida: &dyn Fn(&str) -> bool,
    descarga: &Path,
    listo: &mut Option<PathBuf>,
) -> Result<PathBuf, String> {
    if !valida(&info.url) {
        return Err("la dirección de descarga no es válida".into());
    }
    let (total, huella) = bajar_a_archivo(&agente(version_actual), &info.url, descarga)?;
    if info.tamano.is_some_and(|t| t != total) {
        return Err("la descarga quedó incompleta".into());
    }
    if info.sha256.as_deref().is_some_and(|h| h != huella) {
        return Err("la descarga no coincide con la publicada".into());
    }
    match paquete {
        Paquete::TarGz => {
            let nuevo = nombre_temporal(carpeta, "nuevo");
            *listo = Some(nuevo.clone());
            extraer_programa(descarga, &nuevo)?;
            let _ = fs::remove_file(descarga);
            Ok(nuevo)
        }
        Paquete::Exe => {
            let mut cabecera = [0u8; 2];
            File::open(descarga)
                .and_then(|mut f| f.read_exact(&mut cabecera))
                .map_err(|e| format!("no se pudo comprobar el archivo: {e}"))?;
            if &cabecera != b"MZ" {
                return Err("el archivo descargado no es un programa de Windows".into());
            }
            Ok(descarga.to_path_buf())
        }
    }
}

/// Descarga y comprueba la versión nueva; devuelve la ruta del programa listo para usar (en `carpeta`).
pub fn descargar(
    info: &Info,
    carpeta: &Path,
    paquete: Paquete,
    version_actual: &str,
    valida: &dyn Fn(&str) -> bool,
) -> Result<PathBuf, String> {
    let descarga = nombre_temporal(carpeta, "descarga");
    let mut listo = None;
    match descargar_interno(info, carpeta, paquete, version_actual, valida, &descarga, &mut listo) {
        Ok(ruta) => Ok(ruta),
        Err(error) => {
            // No deja restos si algo falla.
            let _ = fs::remove_file(&descarga);
            if let Some(resto) = listo {
                let _ = fs::remove_file(resto);
            }
            Err(error)
        }
    }
}

/// Pone el programa nuevo en el lugar del actual. El actual queda como «.old» hasta que se borre.
pub fn reemplazar_ejecutable(actual: &Path, nuevo: &Path) -> std::io::Result<()> {
    let mut viejo = actual.as_os_str().to_owned();
    viejo.push(".old");
    let viejo = PathBuf::from(viejo);
    match fs::remove_file(&viejo) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    fs::rename(actual, &viejo)?; // un programa en uso se puede renombrar, aunque no borrar
    if let Err(error) = fs::rename(nuevo, actual) {
        let _ = fs::rename(&viejo, actual); // si falla, vuelve todo a como estaba
        return Err(error);
    }
    Ok(())
}

/// Elimina el programa anterior que quedó como «.old» tras actualizar. true si ya no hay restos.
pub fn borrar_restos(ruta: &Path) -> bool {
    let mut viejo = ruta.as_os_str().to_owned();
    viejo.push(".old");
    match fs::remove_file(PathBuf::from(viejo)) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false, // todavía en uso: se reintenta más tarde
    }
}

/// Descarga la versión nueva y la deja en lugar de `actual`.
pub fn instalar_en(
    info: &Info,
    version_actual: &str,
    actual: &Path,
    paquete: Paquete,
    valida: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let carpeta = actual.parent().ok_or("no se encontró la carpeta del programa")?;
    let nuevo = descargar(info, carpeta, paquete, version_actual, valida)?;
    if let Err(error) = reemplazar_ejecutable(actual, &nuevo) {
        let _ = fs::remove_file(&nuevo);
        return Err(format!("no se pudo reemplazar el programa: {error}"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Dónde está instalado el programa y qué se puede hacer con él
// ---------------------------------------------------------------------------

/// Ruta del programa instalado (el archivo que se reemplaza), o None si no se puede actualizar solo:
/// compilación de desarrollo, Mac, o Linux fuera de un AppImage.
pub fn ruta_instalada() -> Option<PathBuf> {
    if cfg!(debug_assertions) || paquete_del_sistema().is_none() {
        return None;
    }
    let ruta = if cfg!(target_os = "linux") {
        PathBuf::from(std::env::var_os("APPIMAGE")?) // el archivo .AppImage, no su copia montada
    } else {
        std::env::current_exe().ok()?
    };
    ruta.is_file().then_some(ruta)
}

/// ¿Se puede escribir en la carpeta? (por ejemplo, no en `C:\Program Files`).
fn carpeta_escribible(carpeta: &Path) -> bool {
    let prueba = nombre_temporal(carpeta, "prueba");
    match File::create_new(&prueba) {
        Ok(_) => {
            let _ = fs::remove_file(&prueba);
            true
        }
        Err(_) => false,
    }
}

/// Windows y Linux, programa compilado y carpeta con permiso de escritura.
pub fn puede_autoactualizar() -> bool {
    ruta_instalada().and_then(|r| r.parent().map(carpeta_escribible)).unwrap_or(false)
}

/// Descarga la versión nueva y la deja en lugar del programa instalado. Devuelve su ruta.
pub fn instalar(info: &Info, version_actual: &str) -> Result<PathBuf, String> {
    let paquete = paquete_del_sistema().ok_or("este sistema no se actualiza solo")?;
    let actual = ruta_instalada().ok_or("no se encontró el programa instalado")?;
    instalar_en(info, version_actual, &actual, paquete, &descarga_valida)?;
    Ok(actual)
}

/// Abre la página de la versión en el navegador (solo direcciones de github.com).
pub fn abrir_en_navegador(url: &str) -> Result<(), String> {
    if !url.starts_with(PREFIJO_PAGINA) {
        return Err("dirección no permitida".into());
    }
    #[cfg(windows)]
    let resultado = {
        use std::os::windows::process::CommandExt;
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(0x0800_0000) // sin ventana de consola
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let resultado = Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let resultado = Command::new("xdg-open").arg(url).spawn();
    resultado.map(|_| ()).map_err(|e| format!("no se pudo abrir el navegador: {e}"))
}

/// Abre el programa actualizado como proceso independiente. Lleva `--actualizado`: la copia nueva
/// espera unos segundos antes de arrancar, para que esta termine de cerrarse (ver `main.rs`).
pub fn relanzar(ruta: &Path) -> Result<(), String> {
    let mut orden = Command::new(ruta);
    orden.arg("--actualizado").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Que la copia nueva no herede los datos del AppImage que se está cerrando.
    for variable in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        orden.env_remove(variable);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        orden.creation_flags(0x0000_0008 | 0x0000_0200); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        orden.process_group(0);
    }
    orden.spawn().map(|_| ()).map_err(|e| format!("no se pudo abrir el programa nuevo: {e}"))
}

// ---------------------------------------------------------------------------
// Pruebas (corren con `cargo test`; usan un servidor local que imita a GitHub)
// ---------------------------------------------------------------------------
#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::Arc;

    fn todo_vale(_: &str) -> bool {
        true
    }

    fn carpeta_de_prueba(nombre: &str) -> PathBuf {
        let ruta = std::env::temp_dir().join(format!("teclado-act-{nombre}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ruta);
        fs::create_dir_all(&ruta).unwrap();
        ruta
    }

    fn sha(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    /// Servidor mínimo: responde con el cuerpo asociado a cada ruta (404 si no existe).
    fn servidor(rutas: HashMap<String, Vec<u8>>) -> String {
        let oyente = TcpListener::bind("127.0.0.1:0").unwrap();
        let direccion = format!("http://{}", oyente.local_addr().unwrap());
        let rutas = Arc::new(rutas);
        std::thread::spawn(move || {
            for conexion in oyente.incoming() {
                let Ok(mut conexion) = conexion else { continue };
                let rutas = rutas.clone();
                std::thread::spawn(move || {
                    let mut lector = BufReader::new(conexion.try_clone().unwrap());
                    let mut linea = String::new();
                    lector.read_line(&mut linea).unwrap();
                    loop {
                        let mut cabecera = String::new();
                        lector.read_line(&mut cabecera).unwrap();
                        if cabecera == "\r\n" || cabecera.is_empty() {
                            break;
                        }
                    }
                    let ruta = linea.split_whitespace().nth(1).unwrap_or("/").to_string();
                    match rutas.get(&ruta) {
                        Some(cuerpo) => {
                            let cabecera = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                cuerpo.len()
                            );
                            let _ = conexion.write_all(cabecera.as_bytes());
                            let _ = conexion.write_all(cuerpo);
                        }
                        None => {
                            let _ = conexion.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                    }
                });
            }
        });
        direccion
    }

    fn tar_gz(nombre: &str, contenido: &[u8]) -> Vec<u8> {
        let mut constructor = tar::Builder::new(Vec::new());
        let mut cabecera = tar::Header::new_gnu();
        cabecera.set_size(contenido.len() as u64);
        cabecera.set_mode(0o644);
        cabecera.set_cksum();
        constructor.append_data(&mut cabecera, nombre, contenido).unwrap();
        let sin_comprimir = constructor.into_inner().unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&sin_comprimir).unwrap();
        gz.finish().unwrap()
    }

    fn info(url: &str, cuerpo: &[u8]) -> Info {
        Info {
            version: "2.2".into(),
            url: url.into(),
            tamano: Some(cuerpo.len() as u64),
            sha256: Some(sha(cuerpo)),
            pagina: "https://github.com/x/y/releases/tag/teclado-v2.2".into(),
        }
    }

    #[test]
    fn etiquetas_del_teclado() {
        assert_eq!(version_de_etiqueta("teclado-v2.1").as_deref(), Some("2.1"));
        assert_eq!(version_de_etiqueta("Teclado-V1.8.2").as_deref(), Some("1.8.2"));
        assert_eq!(version_de_etiqueta("teclado-científico-v3").as_deref(), Some("3"));
        assert_eq!(version_de_etiqueta("teclado-cientifico-v2.0").as_deref(), Some("2.0"));
        for mala in ["anotomia-v1.0", "v2.1", "teclado-2.1", "teclado-v", "teclado-v2.", "teclado-v2.x", "teclado-v2.1-beta", ""] {
            assert_eq!(version_de_etiqueta(mala), None, "{mala}");
        }
    }

    #[test]
    fn comparacion_de_versiones() {
        let t = |s: &str| version_a_tupla(s).unwrap();
        assert!(es_mas_nueva(&t("2.1"), &t("2.0.0")));
        assert!(es_mas_nueva(&t("2.1.1"), &t("2.1.0")));
        assert!(es_mas_nueva(&t("10.0"), &t("9.9.9")));
        assert!(!es_mas_nueva(&t("2.1"), &t("2.1.0")), "2.1 y 2.1.0 son la misma versión");
        assert!(!es_mas_nueva(&t("2.0"), &t("2.1.0")));
        assert!(es_mas_nueva(&t("2.0"), &t("1.8.2")), "quien viene de la versión de Python se actualiza a la 2.x");
        assert_eq!(version_a_tupla("x"), None);
        assert_eq!(version_a_tupla(""), None);
        assert_eq!(version_a_tupla("1..2"), None);
    }

    #[test]
    fn direcciones_de_descarga() {
        assert!(descarga_valida("https://github.com/Juliancaba20/hipocampus/releases/download/teclado-v2.1/a.exe"));
        assert!(descarga_valida("https://github.com/nuevo-nombre/repo.v2/releases/download/x/y"));
        for mala in [
            "http://github.com/a/b/releases/download/x",
            "https://github.com.evil.com/a/b/releases/download/x",
            "https://evil.com/github.com/a/b/releases/download/x",
            "https://github.com/a/releases/download/x",
            "https://github.com/a/b/releases/latest",
            "https://github.com/a b/c/releases/download/x",
            "https://github.com//b/releases/download/x",
            "",
        ] {
            assert!(!descarga_valida(mala), "{mala}");
        }
    }

    fn publicacion(etiqueta: &str, extra: Value) -> Value {
        let mut v = json!({
            "tag_name": etiqueta, "draft": false, "prerelease": false,
            "html_url": format!("https://github.com/o/r/releases/tag/{etiqueta}"),
            "assets": [
                {"name": "otro.txt", "state": "uploaded", "size": 5,
                 "browser_download_url": format!("https://github.com/o/r/releases/download/{etiqueta}/otro.txt")},
                {"name": "TecladoCientifico-Windows.exe", "state": "uploaded", "size": 1234,
                 "digest": "sha256:ABCDEF",
                 "browser_download_url": format!("https://github.com/o/r/releases/download/{etiqueta}/TecladoCientifico-Windows.exe")}
            ]
        });
        if let (Some(a), Some(b)) = (v.as_object_mut(), extra.as_object()) {
            for (k, x) in b {
                a.insert(k.clone(), x.clone());
            }
        }
        v
    }

    #[test]
    fn elige_la_version_mas_nueva_del_teclado() {
        let lista = json!([
            publicacion("anotomia-v9.0", json!({})),
            publicacion("teclado-v2.0", json!({})),
            publicacion("teclado-v2.2", json!({})),
            publicacion("teclado-v2.3", json!({"draft": true})),
            publicacion("teclado-v2.4", json!({"prerelease": true})),
            publicacion("teclado-v2.1", json!({})),
        ]);
        let hallada = elegir_version(&lista, "TecladoCientifico-Windows.exe", "2.0.0", &descarga_valida).unwrap();
        assert_eq!(hallada.version, "2.2");
        assert_eq!(hallada.tamano, Some(1234));
        assert_eq!(hallada.sha256.as_deref(), Some("abcdef"), "la huella se guarda en minúsculas");
        assert_eq!(hallada.pagina, "https://github.com/o/r/releases/tag/teclado-v2.2");
        assert!(hallada.url.ends_with("/teclado-v2.2/TecladoCientifico-Windows.exe"));
    }

    #[test]
    fn no_hay_version_nueva_si_ya_esta_al_dia() {
        let lista = json!([publicacion("teclado-v2.1", json!({})), publicacion("teclado-v2.0", json!({}))]);
        assert_eq!(elegir_version(&lista, "TecladoCientifico-Windows.exe", "2.1.0", &descarga_valida), None);
        assert_eq!(elegir_version(&lista, "TecladoCientifico-Windows.exe", "3.0.0", &descarga_valida), None);
    }

    #[test]
    fn ignora_lo_que_no_sirve() {
        // sin el archivo de este sistema, con una dirección ajena o con el archivo sin terminar de subir
        let sin_archivo = json!([publicacion("teclado-v2.2", json!({"assets": []}))]);
        assert_eq!(elegir_version(&sin_archivo, "TecladoCientifico-Windows.exe", "2.0.0", &descarga_valida), None);
        let ajena = json!([publicacion("teclado-v2.2", json!({"assets": [
            {"name": "TecladoCientifico-Windows.exe", "state": "uploaded",
             "browser_download_url": "https://evil.com/TecladoCientifico-Windows.exe"}]}))]);
        assert_eq!(elegir_version(&ajena, "TecladoCientifico-Windows.exe", "2.0.0", &descarga_valida), None);
        let sin_terminar = json!([publicacion("teclado-v2.2", json!({"assets": [
            {"name": "TecladoCientifico-Windows.exe", "state": "starter",
             "browser_download_url": "https://github.com/o/r/releases/download/teclado-v2.2/TecladoCientifico-Windows.exe"}]}))]);
        assert_eq!(elegir_version(&sin_terminar, "TecladoCientifico-Windows.exe", "2.0.0", &descarga_valida), None);
        // respuestas que no son una lista (por ejemplo, el aviso de límite de GitHub)
        for rara in [json!({"message": "API rate limit exceeded"}), json!(null), json!("x"), json!([1, "a", null])] {
            assert_eq!(elegir_version(&rara, "TecladoCientifico-Windows.exe", "2.0.0", &descarga_valida), None);
        }
        // sin huella ni tamaño publicados (versiones viejas de GitHub): igual se ofrece
        let sin_huella = json!([publicacion("teclado-v2.2", json!({"assets": [
            {"name": "TecladoCientifico-Windows.exe", "state": "uploaded",
             "browser_download_url": "https://github.com/o/r/releases/download/teclado-v2.2/TecladoCientifico-Windows.exe"}]}))]);
        let h = elegir_version(&sin_huella, "TecladoCientifico-Windows.exe", "2.0.0", &descarga_valida).unwrap();
        assert_eq!((h.tamano, h.sha256), (None, None));
    }

    #[test]
    fn consulta_a_un_servidor_y_encuentra_la_version() {
        let cuerpo = serde_json::to_vec(&json!([publicacion("teclado-v2.2", json!({}))])).unwrap();
        let base = servidor(HashMap::from([("/releases".to_string(), cuerpo)]));
        let hallada = consultar_en(&format!("{base}/releases"), "TecladoCientifico-Windows.exe", "2.0.0", &descarga_valida)
            .unwrap()
            .unwrap();
        assert_eq!(hallada.version, "2.2");
        // ya al día
        let al_dia = consultar_en(&format!("{base}/releases"), "TecladoCientifico-Windows.exe", "2.2.0", &descarga_valida);
        assert_eq!(al_dia, Ok(None));
        // errores de red o de respuesta: se informan, no se rompe nada
        assert!(consultar_en(&format!("{base}/no-existe"), "x", "2.0.0", &todo_vale).is_err());
        let basura = servidor(HashMap::from([("/r".to_string(), b"esto no es json".to_vec())]));
        assert!(consultar_en(&format!("{basura}/r"), "x", "2.0.0", &todo_vale).is_err());
        assert!(consultar_en("http://127.0.0.1:1/r", "x", "2.0.0", &todo_vale).is_err());
    }

    #[test]
    fn descarga_correcta_de_un_exe() {
        let exe = [b"MZ".as_slice(), &[7u8; 5000]].concat();
        let base = servidor(HashMap::from([("/a.exe".to_string(), exe.clone())]));
        let carpeta = carpeta_de_prueba("exe-ok");
        let listo = descargar(&info(&format!("{base}/a.exe"), &exe), &carpeta, Paquete::Exe, "2.0.0", &todo_vale).unwrap();
        assert_eq!(fs::read(&listo).unwrap(), exe);
        assert_eq!(listo.parent().unwrap(), carpeta);
        fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn descarga_rechazada_no_deja_restos() {
        let exe = [b"MZ".as_slice(), &[1u8; 4000]].concat();
        let sin_mz = vec![9u8; 4000];
        let base = servidor(HashMap::from([("/a.exe".to_string(), exe.clone()), ("/b.exe".to_string(), sin_mz.clone())]));
        let carpeta = carpeta_de_prueba("exe-mal");
        let url = format!("{base}/a.exe");

        let mut i = info(&url, &exe);
        i.sha256 = Some("0".repeat(64));
        assert_eq!(descargar(&i, &carpeta, Paquete::Exe, "2.0.0", &todo_vale), Err("la descarga no coincide con la publicada".into()));

        let mut i = info(&url, &exe);
        i.tamano = Some(exe.len() as u64 + 1);
        assert_eq!(descargar(&i, &carpeta, Paquete::Exe, "2.0.0", &todo_vale), Err("la descarga quedó incompleta".into()));

        let i = info(&format!("{base}/b.exe"), &sin_mz);
        assert_eq!(
            descargar(&i, &carpeta, Paquete::Exe, "2.0.0", &todo_vale),
            Err("el archivo descargado no es un programa de Windows".into())
        );

        assert!(descargar(&info(&url, &exe), &carpeta, Paquete::Exe, "2.0.0", &descarga_valida).is_err(), "dirección no válida");
        assert!(descargar(&info(&format!("{base}/no-existe"), &exe), &carpeta, Paquete::Exe, "2.0.0", &todo_vale).is_err());

        assert_eq!(fs::read_dir(&carpeta).unwrap().count(), 0, "no debe quedar ningún archivo temporal");
        fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn descarga_correcta_de_un_paquete_de_linux() {
        let programa = vec![0x7f, b'E', b'L', b'F', 1, 2, 3, 4];
        let paquete = tar_gz("TecladoCientifico", &programa);
        let base = servidor(HashMap::from([("/a.tar.gz".to_string(), paquete.clone())]));
        let carpeta = carpeta_de_prueba("tar-ok");
        let listo = descargar(&info(&format!("{base}/a.tar.gz"), &paquete), &carpeta, Paquete::TarGz, "2.0.0", &todo_vale).unwrap();
        assert_eq!(fs::read(&listo).unwrap(), programa);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&listo).unwrap().permissions().mode() & 0o777, 0o755);
        }
        assert_eq!(fs::read_dir(&carpeta).unwrap().count(), 1, "solo queda el programa listo");
        fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn paquete_de_linux_sin_el_programa_se_rechaza() {
        let paquete = tar_gz("otra-cosa", b"hola");
        let base = servidor(HashMap::from([("/a.tar.gz".to_string(), paquete.clone())]));
        let carpeta = carpeta_de_prueba("tar-mal");
        let r = descargar(&info(&format!("{base}/a.tar.gz"), &paquete), &carpeta, Paquete::TarGz, "2.0.0", &todo_vale);
        assert_eq!(r, Err("el paquete no contiene el programa".into()));
        assert_eq!(fs::read_dir(&carpeta).unwrap().count(), 0);
        fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn actualizar_reemplaza_el_programa_y_deja_el_viejo_como_old() {
        let nuevo = [b"MZ".as_slice(), b"programa nuevo"].concat();
        let base = servidor(HashMap::from([("/a.exe".to_string(), nuevo.clone())]));
        let carpeta = carpeta_de_prueba("reemplazo");
        let actual = carpeta.join("TecladoCientifico.exe");
        fs::write(&actual, b"MZ programa viejo").unwrap();

        instalar_en(&info(&format!("{base}/a.exe"), &nuevo), "2.0.0", &actual, Paquete::Exe, &todo_vale).unwrap();
        assert_eq!(fs::read(&actual).unwrap(), nuevo);
        let viejo = carpeta.join("TecladoCientifico.exe.old");
        assert_eq!(fs::read(&viejo).unwrap(), b"MZ programa viejo");
        assert_eq!(fs::read_dir(&carpeta).unwrap().count(), 2, "solo el programa y el .old");

        assert!(borrar_restos(&actual));
        assert!(!viejo.exists());
        assert!(borrar_restos(&actual), "sin restos también cuenta como limpio");
        fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn si_falla_la_descarga_el_programa_actual_queda_intacto() {
        let nuevo = [b"MZ".as_slice(), b"programa nuevo"].concat();
        let base = servidor(HashMap::from([("/a.exe".to_string(), nuevo.clone())]));
        let carpeta = carpeta_de_prueba("intacto");
        let actual = carpeta.join("TecladoCientifico.exe");
        fs::write(&actual, b"MZ programa viejo").unwrap();
        let mut i = info(&format!("{base}/a.exe"), &nuevo);
        i.sha256 = Some("f".repeat(64));
        assert!(instalar_en(&i, "2.0.0", &actual, Paquete::Exe, &todo_vale).is_err());
        assert_eq!(fs::read(&actual).unwrap(), b"MZ programa viejo");
        assert_eq!(fs::read_dir(&carpeta).unwrap().count(), 1);
        fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn reemplazar_vuelve_atras_si_no_puede_poner_el_nuevo() {
        let carpeta = carpeta_de_prueba("atras");
        let actual = carpeta.join("TecladoCientifico.exe");
        fs::write(&actual, b"viejo").unwrap();
        let no_existe = carpeta.join("no-existe.nuevo");
        assert!(reemplazar_ejecutable(&actual, &no_existe).is_err());
        assert_eq!(fs::read(&actual).unwrap(), b"viejo", "el programa actual debe volver a su lugar");
        assert!(!carpeta.join("TecladoCientifico.exe.old").exists());
        fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn la_pagina_solo_se_abre_si_es_de_github() {
        assert!(abrir_en_navegador("https://evil.com/x").is_err());
        assert!(abrir_en_navegador("file:///etc/passwd").is_err());
        assert!(abrir_en_navegador("javascript:alert(1)").is_err());
    }

    #[test]
    fn las_compilaciones_de_desarrollo_no_se_reemplazan() {
        // `cargo test` y `cargo run` compilan en modo debug: el programa en uso (el de cargo) jamás se toca.
        assert_eq!(ruta_instalada(), None);
        assert!(!puede_autoactualizar());
    }

    #[cfg(unix)]
    #[test]
    fn relanzar_abre_el_programa_con_el_argumento_y_sin_los_datos_del_appimage() {
        use std::os::unix::fs::PermissionsExt;
        let carpeta = carpeta_de_prueba("relanzar");
        let programa = carpeta.join("nuevo.sh");
        let marca = carpeta.join("marca.txt");
        fs::write(
            &programa,
            format!("#!/bin/sh\necho \"args=$1 appimage=[$APPIMAGE] appdir=[$APPDIR]\" > '{}'\n", marca.display()),
        )
        .unwrap();
        fs::set_permissions(&programa, fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("APPIMAGE", "/tmp/viejo.AppImage");
        std::env::set_var("APPDIR", "/tmp/.mount_viejo");
        relanzar(&programa).unwrap();
        for _ in 0..100 {
            if marca.exists() && fs::metadata(&marca).map(|m| m.len() > 0).unwrap_or(false) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(fs::read_to_string(&marca).unwrap().trim(), "args=--actualizado appimage=[] appdir=[]");
        assert!(relanzar(&carpeta.join("no-existe")).is_err());
        std::env::remove_var("APPIMAGE");
        std::env::remove_var("APPDIR");
        fs::remove_dir_all(&carpeta).unwrap();
    }

    #[test]
    fn carpeta_sin_permiso_no_se_actualiza_sola() {
        assert!(carpeta_escribible(&std::env::temp_dir()));
        assert!(!carpeta_escribible(Path::new("/no/existe/esta/carpeta")));
    }
}
