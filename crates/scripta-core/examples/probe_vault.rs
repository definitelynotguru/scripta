fn main() {
    let path = std::env::args().nth(1).expect("vault path");
    let start = std::time::Instant::now();
    let mut vault = scripta_core::Vault::open(std::path::Path::new(&path)).expect("open");
    let scan = start.elapsed();
    let query = scripta_core::SnippetQuery {
        search: Some("needle".into()),
        ..Default::default()
    };
    let start = std::time::Instant::now();
    let hits = vault.search(&query).len();
    let search_all = start.elapsed();
    let query = scripta_core::SnippetQuery {
        search: Some("editedsearchsentinelxyz".into()),
        ..Default::default()
    };
    let start = std::time::Instant::now();
    let zero = vault.search(&query).len();
    let search_none = start.elapsed();
    println!(
        "scan: {:?} | search-all({hits}): {:?} | search-nohit({zero}): {:?}",
        scan, search_all, search_none
    );
}
