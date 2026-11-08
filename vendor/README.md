# Vendored crates

`librashader-runtime-vk` is librashader-runtime-vk 0.12.0 (MPL-2.0) from
crates.io with one change in `src/filter_chain.rs`: `FilterChainVulkan::set_hold`.
While held, `frame()` skips the feedback ping-pong swap and the history push,
so a subframe redraws the current frame instead of advancing persistence
effects (afterglow, phosphor-persistence, motion blur) once more.
