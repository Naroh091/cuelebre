# 0003. Framework de la interfaz

- **Estado**: aceptada
- **Fecha**: 14 de diciembre de 2026
- **Issue**: COE-22

## Contexto

La interfaz de Cuelebre es una aplicación web dentro de Tauri 2. Hay que elegir con qué se construye. Las dos opciones consideradas son Svelte 5 y React.

Lo que condiciona la elección:

- La dirección visual ya está decidida: la maqueta `design/opciones/c-v2-espacio-de-trabajo.html`. Es HTML y CSS con mucho estilo propio: variables, máscaras, un resplandor que tiñe la interfaz y temas de color.
- El estado vive en el núcleo en Rust (ADR 0002). La interfaz pinta lo que recibe por suscripciones y lanza tareas; no gestiona datos por su cuenta.
- Cuelebre promete ser más ligero que Mailspring, que usa React sobre Electron.

## Decisión

La interfaz se construye con **Svelte 5** y TypeScript, empaquetada con Vite.

## Consecuencias

A favor:

- La maqueta se traslada casi tal cual: Svelte trabaja sobre HTML y CSS, con estilos acotados por componente. No hace falta elegir además una solución de estilos.
- Compila a código sin un runtime pesado: menos memoria y arranque más rápido en la webview.
- La reactividad de Svelte 5 basta para reflejar el estado que envía el núcleo, sin una biblioteca de estado aparte.

En contra:

- El ecosistema es más pequeño. El punto más delicado es el editor de texto enriquecido del redactor: las mejores opciones nacieron para React. Se usará una que funcione sin React, como Tiptap, asumiendo menos ejemplos y componentes hechos.
- Menos gente lo conoce, lo que puede reducir las contribuciones externas.
- No se reutiliza código de interfaz de Mailspring, que es React. Importa poco: el diseño nuevo no se parece y ese código es antiguo.

Queda por decidir, cuando se monte el proyecto de interfaz: si se usa SvelteKit en modo estático o Svelte a secas, la biblioteca del editor y cómo se virtualiza la lista de conversaciones.
