# Escribir mientras el agente trabaja

Puedes escribir en cualquier momento. Lo que pasa depende de la tecla.

| Quieres | Terminal | Página |
|---|---|---|
| Enviar esto después del turno | Enter | Enter, o **Queue** |
| Cambiar lo que está haciendo ahora | Ctrl+S | ⌘Enter (Ctrl+Enter), o **Steer** |
| Detenerlo | Esc | Esc, o **Stop** |

Si tu terminal se queda con Ctrl+S, escribe `/steer` y el texto.

## La cola

Un mensaje en la cola empieza cuando termina el turno:

```text
  … run      sleep 6 && echo done                                                               3s
    next     then write the notes                                                           queued
```

`/queue` muestra lo que espera. En la página, cada mensaje en espera tiene un lápiz para editarlo y una cruz para quitarlo. Lo que lleva adjunto ya no se puede cambiar.

## Steer

Steer detiene la llamada en curso y le da al agente tu mensaje dentro del mismo turno:

```text
  run the slow tests                                                                             1
    run      sleep 6 && echo done                                              stopped by you · 4s
    steered  only look at src/export.py

  Understood. I only look at src/export.py now.
```

Lo que ya había terminado se queda. Un comando detenido a la mitad pudo haber hecho parte de su trabajo, y al agente se le pide que lo revise.

Usa steer cuando va por mal camino. Usa la cola cuando lo siguiente puede esperar.

## Detener

Esc termina el turno. El chat y los archivos quedan como estaban en ese momento. Haecceity también detiene los comandos y subagentes que inició el turno. Escribe otro mensaje para seguir, o [vuelve atrás](go-back.md).

Para detener solo un comando que quedó en segundo plano, como un servidor, usa `/tasks`:

```text
  /tasks
    note     background commands (left running by bash):
               1  npm run dev > /dev/null 2>&1 &      started 0:03 ago
             stop a background command with /tasks stop <n>
```
