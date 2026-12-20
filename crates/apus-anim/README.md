# apus-anim

## Boundaries

- Pure, deterministic property animation primitives (`Easing`, `Tween`, `ColorTween`, `Spring`) with `#![forbid(unsafe_code)]` and zero external dependencies.
- Does not own timers, threads, or windowing; `apus-runtime` drives `tick_animations(dt_ms)` and `apus-platform` schedules frame ticks only while animations are active.

## Verification

```bash
cargo test -p apus-anim
```
