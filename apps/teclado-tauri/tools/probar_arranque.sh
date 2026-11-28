#!/bin/bash
# Arranca el teclado en una pantalla virtual (Linux) y comprueba que la ventana cargó de verdad.
# Uso: tools/probar_arranque.sh RUTA_DEL_EJECUTABLE [argumentos...]
#   (para un AppImage:  tools/probar_arranque.sh ./TecladoCientifico --appimage-extract-and-run)
# La pantalla anota «animaciones: …» en diagnostico.log al terminar de armarse: si esa línea no
# está, el programa abrió pero la interfaz no llegó a cargar. Cualquier otra línea de la interfaz
# en ese archivo es un error de la pantalla.
set -u
[ $# -ge 1 ] || { echo "Falta la ruta del ejecutable."; exit 2; }
ESPERA="${ESPERA:-12}"
export XDG_CONFIG_HOME="$(mktemp -d)"
export GDK_BACKEND=x11 WEBKIT_DISABLE_COMPOSITING_MODE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1
export RUST_BACKTRACE=1
LOG="$XDG_CONFIG_HOME/TecladoCientifico/diagnostico.log"
# Todo lo que el programa escriba en pantalla (errores de GTK, WebKit o del propio programa) se guarda
# aquí y se muestra si el arranque falla: antes se descartaba y el motivo real del cierre quedaba oculto.
export SALIDA="$XDG_CONFIG_HOME/salida-del-programa.txt"
mostrar_salida() {
  echo "--- salida del programa (últimas 80 líneas):"
  tail -n 80 "$SALIDA" 2>/dev/null || echo "(vacía)"
}

interno="$(mktemp)"
cat > "$interno" <<'EOS'
#!/bin/bash
"$@" > "$SALIDA" 2>&1 &
pid=$!
sleep "$ESPERA"
if ! kill -0 "$pid" 2>/dev/null; then
  wait "$pid"
  echo "El programa terminó antes de tiempo: falló el arranque (código de salida: $?)."
  exit 1
fi
kill "$pid"
wait "$pid" 2>/dev/null
exit 0
EOS
chmod +x "$interno"

export ESPERA
xvfb-run -a -s "-screen 0 1280x800x24" dbus-run-session -- "$interno" "$@"
resultado=$?
echo "--- diagnostico.log:"
cat "$LOG" 2>/dev/null || echo "(no se creó)"
if [ "$resultado" -ne 0 ]; then
  mostrar_salida
  exit 1
fi
if ! grep -q "animaciones:" "$LOG" 2>/dev/null; then
  echo "La ventana abrió pero la interfaz no llegó a cargar."
  mostrar_salida
  exit 1
fi
otros="$(grep "^\[interfaz\]" "$LOG" | grep -v "animaciones:" || true)"
if [ -n "$otros" ]; then
  echo "La interfaz informó errores:"
  echo "$otros"
  mostrar_salida
  exit 1
fi
echo "Arranque correcto: la interfaz cargó sin errores."
