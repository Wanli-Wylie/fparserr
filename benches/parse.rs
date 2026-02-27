use criterion::{criterion_group, criterion_main, Criterion};

fn parse_benchmark(_c: &mut Criterion) {
    // TODO: add benchmarks as parser modules are implemented
}

criterion_group!(benches, parse_benchmark);
criterion_main!(benches);
