# Istmora

**Un dock y una isla para Windows 11, en una sola app.** Sustituye la barra de tareas mientras está abierta y la restaura al salir.

![Escritorio con el dock ampliado](capturas/escritorio.png)

- **Dock** con tus apps, archivos, carpetas, Papelera, bandeja del sistema y ampliación al pasar el cursor.
- **Isla** arriba en el centro, con reloj, calendario, música, búsqueda, tareas, notas, notificaciones, portapapeles y controles rápidos.
- **Vista de tareas** propia, con el contenido de todas las ventanas y el dock siempre delante.
- **Ocho estilos** y cambio automático a oscuro al atardecer.
- **Actualizaciones** con un clic desde los ajustes.
- Un solo ejecutable de unos 10 MB, escrito en Rust, que se instala solo y sin permisos de administrador.

Creado por **Eduardo Jalón**.

## Instalar

1. Descarga `istmora.exe` de la [última versión](https://github.com/EduJalonT/Istmora/releases/latest) y ábrelo.
2. Responde **Sí** para instalarlo. Queda en `%LOCALAPPDATA%\Programs\Istmora`, con acceso en el menú Inicio y ficha en Aplicaciones instaladas. Con **No** se abre desde donde esté y guarda ahí sus ajustes.
3. La primera vez importa las apps ancladas en tu barra de tareas.

Necesita Windows 11 de 64 bits. El ejecutable no está firmado, así que Windows puede mostrar un aviso de SmartScreen la primera vez. Cada versión publica su huella SHA-256 en `SHA256SUMS.txt` para que puedas comprobar la descarga:

```powershell
Get-FileHash .\istmora.exe
```

Para quitarla: Configuración de Windows → Aplicaciones → Aplicaciones instaladas → Istmora → Desinstalar. Pregunta si quieres borrar también tus ajustes y notas. Si la usas sin instalar, sal con clic derecho en el fondo del dock y borra su carpeta.

### Actualizar

Istmora mira en GitHub si hay una versión nueva al abrirse y cada seis horas. Si la hay, lo avisa en el botón de ajustes, y **solo se instala cuando pulsas «Actualizar»**. Antes de cambiar nada comprueba el origen, el tamaño, la huella SHA-256 y que la versión nueva arranque. Tus ajustes se conservan.

La consulta no envía datos tuyos: es una petición normal a la página pública de versiones. Se apaga con «Buscar versiones nuevas automáticamente».

## Capturas

| Isla | Vista de tareas |
|---|---|
| ![Isla abierta en el calendario](capturas/isla.png) | ![Vista de tareas](capturas/vista-de-tareas.png) |

| Ajustes | Estilos |
|---|---|
| ![Ajustes del dock](capturas/ajustes.png) | ![Los ocho estilos](capturas/estilos.png) |

| Ventanas minimizadas |
|---|
| ![Panel con las ventanas minimizadas](capturas/minimizadas.png) |

Abrir la app de nuevo muestra los ajustes, en tres grupos: Aspecto, Comportamiento, y Botones y sistema. Cada botón del dock, la Papelera, los globos de aviso y los nombres al pasar el cursor tienen su interruptor. El botón de ajustes se queda siempre. La configuración del dock se guarda en `istmora.json` y los datos de la isla en la carpeta `isla`, junto al `.exe`.

## Estilos

Se eligen en los ajustes o con clic derecho en el fondo → Estilo.

- **Cristal** (por defecto): desenfoca lo que hay detrás y toma sus colores. Claro u oscuro según el tema de Windows.
- **Oscuro, Claro y Según Windows**: fondo liso. «Según Windows» es claro u oscuro como el tema de Windows; no mira la hora.
- **Orilla, Brasa, Pradera y Lago nocturno**: cristal teñido, con su propio color de énfasis. No cambian el fondo de pantalla.

### De día y de noche

El estilo elegido es el de día. «Cambiar a oscuro» lo sustituye de noche por «Estilo de noche» (Oscuro, Brasa o Lago nocturno):

- **Al atardecer** (por defecto): a la puesta de sol, y vuelve al amanecer. Se calcula sin internet, con el lugar del tiempo de la isla o, si no hay, con el centro del país elegido en Windows.
- **A una hora fija**: entre las horas de «Horario de noche».
- **Nunca**.

La isla lleva el mismo estilo. Con «Isla con el mismo estilo» apagado, o al elegir un tema en sus ajustes, usa el suyo.
Si los efectos de transparencia de Windows están apagados no hay desenfoque, y el cristal se vuelve casi opaco.

«Fondo de los botones» pone una placa cuadrada, circular o ninguna tras Widgets, Vista de tareas, los dos de la bandeja y ajustes.

## Dock

Cada cosa está donde la barra de Windows la tiene:

- **Izquierda:** Widgets.
- **Centro:** Inicio, Vista de tareas y tus apps; al lado, archivos, carpetas, ventanas minimizadas y Papelera.
- **Derecha:** iconos ocultos de la bandeja, apps visibles, Configuración de Windows (el PC) y ajustes de Istmora (la rueda).

En los ajustes, «Distribución» → «Agrupada» lo junta todo en el centro. Con el dock en un lateral, la izquierda pasa a ser arriba y la derecha, abajo.

Con el tamaño por defecto (30) ocupa lo mismo que la barra de Windows 11.

| Acción | Gesto |
|---|---|
| Abrir o cambiar de app | Clic. Si ya está delante: siguiente ventana, o minimizar si solo hay una |
| Menú de la app | Clic derecho o Ctrl + clic |
| Finalizar tarea | Alt + clic derecho |
| Mostrar en el Explorador | Win + clic |
| Abrir o cerrar los widgets de Windows | Botón Widgets, que se puede quitar en los ajustes |
| Ver todas las ventanas y escritorios | Botón Vista de tareas. Clic derecho: anterior, siguiente, nuevo o la vista de Windows |
| Ver las ventanas de una app | Dejar el cursor sobre su icono. Clic en una miniatura para ir a ella, la X o clic central para cerrarla |
| Mostrar el escritorio | Clic en el hueco libre junto al dock; otro clic devuelve las ventanas |
| Cambiar el icono de una app | Clic derecho → Cambiar icono… (PNG, ICO o JPG) |
| Recuperar una ventana minimizada | Clic en su miniatura, junto a la Papelera |
| Apps visibles de la bandeja | Botón con forma de lista, junto a la flecha. Son las que Windows deja junto al reloj, y se puede quitar en los ajustes |
| Iconos ocultos de la bandeja | Flecha del módulo derecho. En las dos listas, elegir una app equivale a su clic derecho nativo |
| Minimizar la app actual / todas las demás | Alt + clic / Alt + Win + clic |
| Reordenar, anclar, desanclar | Arrastrar dentro del dock / entre las ancladas / hacia fuera |
| Abrir un archivo con una app | Arrastrarlo sobre su icono |
| Anclar un archivo o una carpeta | Arrastrarlo a la región de la Papelera, o clic derecho en el fondo del dock |
| Enviar a la Papelera o mover a una carpeta | Arrastrarlo sobre ella |
| Ajustes, isla, Wi-Fi, notificaciones, salir | Clic derecho en el fondo o en el botón de ajustes |
| Navegar con teclado | Win + F3, flechas, Intro, Arriba para el menú, Esc |
| Cerrar la app activa | Win + Mayús + Q |

### Ocultar el dock

En los ajustes, «Ocultar el dock» tiene tres opciones: **Nunca**, **Siempre** (aparece al llevar el cursor al borde) y **Solo si lo tapan** (se esconde cuando una ventana ocupa su sitio). Con las dos últimas el dock no reserva espacio, así que las ventanas maximizadas usan toda la pantalla y el clic en el hueco para mostrar el escritorio no actúa.

### Varios monitores

Hay un dock en cada monitor, todos con las mismas apps y ventanas. Con «Dock en todos los monitores» apagado, solo sale en el principal. La isla aparece siempre en el principal.

### Vista de tareas

El botón y `Win + Tab` abren una vista propia, con el dock siempre delante. Clic para ir a una ventana o a un escritorio, clic central o la X para cerrarla, flechas e Intro con el teclado, Esc para salir. Arrastra una ventana a otro escritorio, o a «Nuevo escritorio», para moverla.
La de Windows sigue en el clic derecho del botón. Tapa el dock: se dibuja en una capa del sistema a la que las apps no llegan.
En los ajustes, «Win + Tab abre la vista de Istmora» devuelve el atajo a Windows si lo apagas; también está en ese menú. Con una app abierta como administrador delante, el atajo siempre abre la de Windows.

### Ventanas minimizadas

Hasta tres, cada una aparece como una ventanita con el icono de su app. Desde cuatro se juntan en un solo icono con contador: al pulsarlo se abre un panel con la miniatura de cada una. Clic para recuperarla, la X o clic central para cerrarla.
En los dos casos se reordenan arrastrándolas. Si una app pregunta algo antes de cerrarse, su ventana pasa al frente.
En los ajustes, «Ventanas minimizadas» permite también verlas siempre una por una o dejarlas en el icono de su app.

## Isla

Está arriba en el centro; pasa el cursor para abrirla. Reúne reloj, calendario, música, búsqueda, IA, tareas, notas, widgets, notificaciones, portapapeles y controles rápidos.
Se apaga en los ajustes del dock. Los suyos se abren desde ahí o con clic derecho sobre ella.

Sus ajustes incluyen «Acerca de», con la autoría, la tecnología y las librerías.

## Si la barra de Windows no vuelve

Un proceso vigilante la restaura aunque la app se cierre de golpe. Para forzarlo a mano:

```powershell
.\istmora.exe --restore
```

`--quit` cierra la app. `--install` y `--uninstall` la instalan y la quitan; con `--quiet`, sin preguntar.

## Cómo lee la bandeja

Windows 11 no deja consultar esos iconos. El dock coloca una ventana intermediaria delante de la barra real,
anota lo que cada app registra y se lo reenvía. Al salir, la barra de Windows conserva todos los iconos.
Las apps abiertas como administrador pueden ignorar el clic, porque Windows lo bloquea.

## Compilar

Con [Rust](https://rustup.rs) para `x86_64-pc-windows-gnu`:

```powershell
.\compilar.ps1
```

Deja el resultado en `dist`. Hacen falta los dos sustitutos de `herramientas`, que el script compila solo.
`.\compilar.ps1 -Test` pasa las pruebas del dock.

| Carpeta | Contenido |
|---|---|
| `src` | Dock, bandeja, vista de tareas, ajustes y actualizador |
| `isla` | Isla |
| `recursos` | Icono de la app |

## Licencia

[MIT](LICENSE) © 2026 Eduardo Jalón. Incluye código y recursos de otros autores; sus avisos están en [LICENCIAS.txt](LICENCIAS.txt) y deben acompañar a cada copia.

Istmora es un proyecto independiente, sin relación con Microsoft. Windows es una marca de Microsoft.
