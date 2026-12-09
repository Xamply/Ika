# Recuerdos

## Panel translúcido sobre el fondo en vídeo (05/12/2026)

![Panel translúcido sobre el fondo](recuerdos/panel-blur-servidores.png)

Hasta el 05/12/2026 la sección **Servidores** mostraba un panel de prueba
encima del fondo animado, con dos botones: **BLUR ON/OFF** y **CAMBIAR FONDO**.

Con Rust, winit y wgpu se podía dibujar un panel con blur o translúcido
encima del fondo en vídeo, en la misma pasada que el wallpaper.
En la versión WebView2 (1.5.x) era más difícil conseguir esto y costaba más
rendimiento: el navegador tenía que componer el vídeo con un
`backdrop-filter` en cada fotograma.

- **BLUR ON:** se captura la zona del fondo que hay detrás del panel, a media
  resolución, y se le aplica un desenfoque gaussiano en dos pasadas
  (`src/glass_blur.wgsl`, `glass_capture` en `src/demo.wgsl`).
- **BLUR OFF:** el panel copiaba el fondo de forma opaca y esa copia se
  guardaba junto con la interfaz. Por eso iba por detrás del vídeo
  ([antes](recuerdos/panel-desincronizado-antes.png)). Se arregló pintando
  solo un tinte semitransparente sobre el fondo real, así que va siempre
  sincronizado.

Se quitó para dejar Servidores vacía y empezar con su contenido real. El
desenfoque sigue vivo en el cristal de la consola.
