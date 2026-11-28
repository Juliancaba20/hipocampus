"""Genera ui/datos.js a partir del teclado de Python, para que los símbolos, los nombres y los
temas de ambas versiones sean exactamente los mismos (sin copiarlos a mano).

Uso (desde la carpeta apps/teclado-tauri):   python tools/generar_datos.py
"""
import json
import os
import sys

AQUI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(AQUI, "..", "..", "teclado"))
import teclado_griego as t  # noqa: E402

# Ajustes propios de la versión 2.x (el teclado de Python 1.8 queda como está): 10 columnas, que
# ordenan la pestaña H₂ en subíndices / superíndices / operadores, y teclas algo más anchas (el alto
# de cada tamaño no cambia) para que entren los nombres de los símbolos en la barra superior.
COLUMNAS_2 = 10
ANCHOS_2 = {"Pequeño": 37, "Normal": 39, "Grande": 44}
PAGINA_FAVORITOS = "★"

datos = {
    "paginas": t.PAGINAS,
    "nombres": t.NOMBRES,
    "temas": t.TEMAS,
    "temaPredeterminado": t.TEMA_PREDETERMINADO,
    "tamanos": {n: {"letra": v[0], "ancho": ANCHOS_2[n], "alto": v[2]} for n, v in t.TAMANOS.items()},
    "tamanoPredeterminado": t.TAMANO_PREDETERMINADO,
    "columnas": COLUMNAS_2,
    "maxRecientes": COLUMNAS_2,
    "alphaPredeterminada": t.ALPHA_PREDETERMINADA,
    "alphaMinima": t.ALPHA_MINIMA,
    "atajoPredeterminado": t.ATAJO_PREDETERMINADO,
    "punto": t.PUNTO,
    "paginaFavoritos": PAGINA_FAVORITOS,
    "maxFavoritos": 3 * COLUMNAS_2,
}
salida = os.path.join(AQUI, "..", "ui", "datos.js")
with open(salida, "w", encoding="utf-8", newline="\n") as f:
    f.write("// Archivo generado por tools/generar_datos.py: no se edita a mano.\n")
    f.write("const DATOS = {\n")
    for clave, valor in datos.items():
        # una línea por dato (las listas de símbolos quedan compactas y fáciles de revisar)
        f.write(f"  {json.dumps(clave)}: {json.dumps(valor, ensure_ascii=False)},\n")
    f.write("};\n")
    f.write("if (typeof module !== 'undefined') module.exports = DATOS;\n")
print("Escrito", os.path.normpath(salida))
