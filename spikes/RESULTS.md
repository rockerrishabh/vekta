# Phase 0 Spike Results (Rolling Log)

> Branch: `spike/phase-0` · Ref: [docs/SPIKE_PLAN.md](../docs/SPIKE_PLAN.md)

## Track A — CPU Baseline (`tiny-skia` v0.12.0 vs `vello_cpu` v0.5.0)

- **Machine**: Windows 11, release profile, single-threaded, `1920x1080`, 5 iterations.
- **Note**: Geometry & solid baseline only (`tiny-skia` also applied linear/radial gradients and blend modes on `S4`). Effects (`DropShadow`, `InnerShadow`, `LayerBlur`, `ProgressiveBlur`, `GlassRefraction`, `NoiseTexture`), angular/diamond gradients, and text shaping are not yet wired into the CPU baseline.

| Scene | Nodes | `tiny-skia` avg | `tiny-skia` p95 | `tiny-skia` FPS | `vello_cpu` avg | `vello_cpu` p95 | `vello_cpu` FPS | Speedup |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `S1_ui_dense` | 10,000 | 172.98 ms | 223.69 ms | 5.8 | 71.45 ms | 81.97 ms | 14.0 | 2.4x |
| `S2_ui_stress` | 50,000 | 425.99 ms | 486.09 ms | 2.3 | 191.44 ms | 227.56 ms | 5.2 | 2.2x |
| `S3_vector_complex` | 400 | 65.37 ms | 70.69 ms | 15.3 | 18.18 ms | 20.38 ms | 55.0 | 3.6x |
| `S4_effects_parity` | 21 | 9.51 ms | 10.70 ms | 105.1 | 2.14 ms | 2.54 ms | 468.1 | 4.4x |
| `S5_typography_color` | 30 | 2.41 ms | 3.66 ms | 414.4 | 1.57 ms | 2.02 ms | 637.9 | 1.5x |

### Early Takeaways
1. **`vello_cpu` is 2.2x–3.6x faster than `tiny-skia`** on pure geometry/fills (`S1`–`S3`), even single-threaded.
2. **Caveat from `vello_cpu` v0.5.0 crate docs**: complex filter graphs are not yet supported (and can panic), and multi-threaded mode lacks simple filter support.
3. **Why GPU matters**: Neither single-threaded CPU rasterizer hits 60 FPS (16.6 ms) on `S1_ui_dense` (10k nodes), confirming the need for a GPU primary backend (`wgpu` + `vello`/`vello_gpu` vs `wgpu` + `lyon`/custom shaders vs Skia).
4. **Upstream discovery**: Linebender now publishes `vello_gpu` sharing `vello_cpu`'s architecture alongside the compute-centric `vello` crate — evaluate it in Track A (#4).
