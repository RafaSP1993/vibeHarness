# ADR-0002: Use Foblex Flow for the node editor

**Status:** Accepted
**Date:** 2026-12-27

## Context

The factory screen needs an editor of connected boxes. The user must be able to drag, connect, delete, zoom and undo. A connection between incompatible boxes must be refused. The editor runs in our Tauri window, with its content security policy and `freezePrototype` active.

We built the same screen twice, with 50 boxes and 80 connections. The prototype code is not in this repository.

## Decision

Use `@foblex/flow` (19.5). Do not use `@swimlane/ngx-graph`.

## Results

| | Foblex Flow 19.5 | ngx-graph 13 |
|---|---|---|
| Starts in our Tauri window | Yes | **No**: a blank page |
| Drag, delete, zoom, minimap | Included | Drag, zoom and minimap included; delete is ours |
| Connect two boxes with the mouse | Included | Not included, we wrote it |
| Undo and redo | Included | Not included, we wrote it |
| Refuse an invalid connection | One method to override | Ours |
| Save to JSON and load | Worked | Worked |
| Keyboard | Select, move, connect and delete included | Nothing included |
| Frames per second while dragging | 60 | 60 |
| Same, with the processor slowed 4 times | 60 | 29 |
| Prototype component | 78 lines | 166 lines |
| Code size, compressed | 81 kB | 83 kB |
| License | MIT | MIT |
| Last activity | Release of 2026-12-13 | Push of 2026-07-29 |
| Open issues | 7 | 114 |

ngx-graph fails with `Cannot assign to read only property 'toString'`, because `freezePrototype` is on. It works only if that protection is turned off, so its other results were measured without it. We do not weaken a protection to use a library.

![Foblex Flow in the Tauri window](images/node-editor-foblex.png)

*Foblex Flow in the Tauri window.*

![ngx-graph in Chrome, without freezePrototype](images/node-editor-ngx-graph.png)

*ngx-graph in Chrome, without `freezePrototype`.*

## How it was measured

- Actions, keyboard and speed: headless Chrome with the same content security policy as the app. Foblex Flow repeated the actions with frozen prototypes. Neither library broke the policy.
- Speed: one box dragged for 3 seconds, counting the frames in which it moved.
- Tauri window: Linux only, to check that each screen loads. Foblex Flow also loaded there.
- **Not checked:** WebView2 on Windows, which uses the same engine as Chrome, and a screen reader. A keyboard connection was tried only with an invalid pair, which was refused.

## Consequences

- Drag, undo and keyboard need little code of ours.
- The rules for valid connections live in our code. Both creating and moving a connection must be checked, because the library handles them in two separate methods. The Rust core checks the graph again when it is saved or run: the UI is not trusted.
- Boxes are visible for a moment before the view is centered. Hide the canvas until `fFullRendered`.
- Box labels for screen readers are ours to write, in Spanish.
- One person publishes the library, a risk if they stop. Keep it inside one component, and store graphs in our own format, never in the library's.

## Follow-up

1. Add the dependency, with its `@foblex/*` companions, in the milestone that builds the factory screen, not before.
2. Repeat the speed check in the app on the user's computer.
