# scope

Watches a render: OpenTelemetry traces and metrics, a processor profile and a memory profile, all linked. No dependencies. It never touches the picture.

```rust
#[global_allocator] static HEAP: scope::Heap = scope::Heap;
let watch = scope::start(config)?;         // Config::from_env() reads OpenTelemetry's own variables
let mut s = scope::stage("trace");         // a step of the program; every thread working meanwhile belongs to it
scope::begin(tile); scope::end(rays, paths); // one tile or batch, from the thread doing it
scope::gauge("render.noise", "1", noise);
println!("{}", watch.finish());
```

- **Where it goes:** `folder` gets `traces.jsonl`, `metrics.jsonl`, `profiles.jsonl` (OTLP JSON lines) and `pieces.csv` (every tile). `endpoint` gets OTLP over HTTP, as Protobuf. Both every 10 seconds, so a long render can be followed. A collector that is away or slow never holds up a render.
- **Processor profile:** each thread is asked where it is after every 10 ms of its own processor time. Needs `-C force-frame-pointers=yes`.
- **Memory profile:** every allocation counted, one in 512 KB looked at closely. Totals are exact, causes are estimates.
- **Names:** `llvm-symbolizer` or `addr2line` (Linux), `atos` and `c++filt` (Mac) read the debug information. Without them addresses stay numbers.
- **Profiles are not yet a stable OpenTelemetry signal** (development version 1, opentelemetry-proto 1.12). Collectors may refuse them; traces and metrics still arrive. All of it lives in `src/otlp.rs`.
- **Encryption:** none. Send to a collector on the same machine or network and let that forward.

`src/sys.rs` holds everything that depends on the system. Its Mac half is tested on Apple silicon.
