//! Storage-engine benchmarks over synthetic vaults of realistic sizes.
//! Run with `cargo bench -p scripta-core`. Numbers land in docs/benchmarks.md.

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use scripta_core::{NewFragment, SnippetPatch, SnippetQuery, Vault};

fn fragment_body(index: usize) -> String {
    // ~2 KB of realistic code-shaped text per fragment.
    let mut body = String::new();
    for line in 0..40 {
        body.push_str(&format!(
            "export function handler{index}x{line}(input: Request) {{ return transform(input, {line}); }}\n"
        ));
    }
    body
}

fn seed_vault(snippets: usize, fragments_per_snippet: usize) -> (tempfile::TempDir, Vault) {
    let dir = tempfile::tempdir().expect("temp vault");
    let mut vault = Vault::open(dir.path()).expect("open vault");
    for index in 0..snippets {
        let id = vault
            .create_snippet(&format!("benchmark-snippet-{index}"), None, None)
            .expect("create snippet");
        for fragment in 0..fragments_per_snippet {
            vault
                .create_fragment(
                    id,
                    NewFragment {
                        label: format!("fragment-{fragment}"),
                        language: "javascript".into(),
                        value: fragment_body(index * 100 + fragment),
                    },
                )
                .expect("create fragment");
        }
    }
    (dir, vault)
}

fn bench_vault_open(c: &mut Criterion) {
    let mut group = c.benchmark_group("vault-open");
    for snippets in [100usize, 500, 1000] {
        let (_dir, mut vault) = seed_vault(snippets, 2);
        drop(vault);
        group.bench_with_input(
            BenchmarkId::new("scan", snippets),
            &snippets,
            |bencher, _| {
                bencher.iter(|| {
                    let vault = Vault::open(_dir.path()).expect("open vault");
                    criterion::black_box(vault.snippets().len());
                });
            },
        );
    }
    group.finish();
}

fn bench_snippet_create(c: &mut Criterion) {
    let mut group = c.benchmark_group("snippet-create");
    for snippets in [100usize, 1000] {
        let (_dir, mut vault) = seed_vault(snippets, 1);
        let mut counter = 0usize;
        group.bench_with_input(
            BenchmarkId::new("create-with-fragment", snippets),
            &snippets,
            |bencher, _| {
                bencher.iter(|| {
                    counter += 1;
                    let id = vault
                        .create_snippet(&format!("extra-{counter}"), None, None)
                        .expect("create snippet");
                    vault
                        .create_fragment(
                            id,
                            NewFragment {
                                label: "f".into(),
                                language: "javascript".into(),
                                value: fragment_body(counter),
                            },
                        )
                        .expect("create fragment");
                });
            },
        );
    }
    group.finish();
}

fn bench_snippet_update(c: &mut Criterion) {
    let (_dir, mut vault) = seed_vault(500, 1);
    let id = vault.snippets()[0].id;
    let mut counter = 0usize;
    c.bench_function("snippet-update-500-vault", |bencher| {
        bencher.iter(|| {
            counter += 1;
            vault
                .update_snippet(
                    id,
                    SnippetPatch {
                        description: Some(Some(format!("revision {counter}"))),
                        ..Default::default()
                    },
                )
                .expect("update snippet");
        });
    });
}

fn bench_search(c: &mut Criterion) {
    let mut group = c.benchmark_group("search");
    for snippets in [100usize, 1000] {
        let (_dir, mut vault) = seed_vault(snippets, 2);
        group.bench_with_input(
            BenchmarkId::new("content-term", snippets),
            &snippets,
            |bencher, _| {
                bencher.iter(|| {
                    let results = vault.search(&SnippetQuery {
                        search: Some("handler".into()),
                        ..Default::default()
                    });
                    criterion::black_box(results.len());
                });
            },
        );
        group.bench_with_input(
            BenchmarkId::new("no-match", snippets),
            &snippets,
            |bencher, _| {
                bencher.iter(|| {
                    let results = vault.search(&SnippetQuery {
                        search: Some("zzqxtneverpresent".into()),
                        ..Default::default()
                    });
                    criterion::black_box(results.len());
                });
            },
        );
    }
    group.finish();
}

fn bench_semantic_rank(c: &mut Criterion) {
    // ranking cost over a pre-populated in-memory index, no model involved.
    let dir = tempfile::tempdir().expect("temp index");
    let mut index = scripta_core::SemanticIndex::open(dir.path().join("index.json")).expect("open index");
    let entries: Vec<scripta_core::CorpusEntry> = (0..2000)
        .map(|i| scripta_core::CorpusEntry {
            key: format!("snippet:{i}"),
            kind: "snippet",
            id: i as u64,
            title: format!("entry {i}"),
            text: fragment_body(i),
            hash: i as u64,
        })
        .collect();
    struct ConstantEmbedder;
    impl scripta_core::Embedder for ConstantEmbedder {
        fn dimensions(&self) -> usize {
            768
        }
        fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
            Ok(texts
                .iter()
                .map(|_| (0..768).map(|i| (i % 7) as f32 * 0.01).collect())
                .collect())
        }
    }
    let mut embedder = ConstantEmbedder;
    index.sync(&entries, &mut embedder, |_, _| {}).expect("sync");
    let query: Vec<f32> = (0..768).map(|i| (i % 5) as f32 * 0.02).collect();
    c.bench_function("semantic-rank-2000-docs", |bencher| {
        bencher.iter(|| {
            criterion::black_box(index.rank(&query, 10));
        });
    });
}

criterion_group!(
    benches,
    bench_vault_open,
    bench_snippet_create,
    bench_snippet_update,
    bench_search,
    bench_semantic_rank
);
criterion_main!(benches);
