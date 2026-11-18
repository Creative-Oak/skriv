use skriv_crdt::CrdtDoc;
use skriv_crdt::loro_flow_backend::LoroFlowDocument;
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let bytes = std::fs::read(path).unwrap();
    let t = Instant::now();
    let odt = skriv_odf::read(bytes).unwrap();
    let t_read = t.elapsed();
    let t = Instant::now();
    let (l, base) = skriv_crdt::codec::import(&odt.doc);
    let t_import = t.elapsed();
    let t = Instant::now();
    let d = LoroFlowDocument::create(&l, 1);
    let t_create = t.elapsed();
    for _ in 0..3 {
        let t = Instant::now();
        let l2 = d.read();
        let t_lread = t.elapsed();
        let t = Instant::now();
        let ex = skriv_crdt::codec::export(&l2, &base);
        let t_export = t.elapsed();
        let t = Instant::now();
        let input = skriv_layout::from_model::build(&ex.doc);
        let t_build = t.elapsed();
        println!(
            "read odt {t_read:?} import {t_import:?} create {t_create:?} | loro read {t_lread:?} export {t_export:?} from_model {t_build:?} paras {}",
            input.paras().len()
        );
    }
    let pid = l
        .body
        .iter()
        .find_map(|n| {
            if let skriv_crdt::logical::LNode::Para(p) = n {
                Some(p.id.clone())
            } else {
                None
            }
        })
        .unwrap();
    let t = Instant::now();
    for _ in 0..100 {
        let _ = d.para(&pid);
    }
    println!("para() x100 {:?}", t.elapsed());
}
