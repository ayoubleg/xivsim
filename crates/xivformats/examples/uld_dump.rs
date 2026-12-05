//! Dumps the node tree of a ULD component or widget: `uld_dump <file.uld> <component id | w<index>>`.
use xivsim_xivformats::uld::{children_of, Node, Uld};

fn walk(nodes: &[Node], parent: i32, depth: usize) {
    for n in children_of(nodes, parent) {
        println!(
            "{}[{}] kind {} at {},{} size {}x{} scale {:.2},{:.2} flags {:#x} mul {:?} add {:?} a {} {:?}",
            "  ".repeat(depth),
            n.id,
            n.kind,
            n.x,
            n.y,
            n.w,
            n.h,
            n.scale_x,
            n.scale_y,
            n.flags,
            n.multiply,
            n.add,
            n.alpha,
            n.data
        );
        if n.child > 0 {
            walk(nodes, n.id as i32, depth + 1);
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let b = std::fs::read(&a[1]).unwrap();
    let u = Uld::parse(&b).unwrap();
    for l in &u.part_lists {
        for (i, p) in l.parts.iter().enumerate() {
            if a.get(3).is_some() {
                println!("list {} part {} asset {} {},{} {}x{}", l.id, i, p.asset_id, p.u, p.v, p.w, p.h);
            }
        }
    }
    let nodes: &[Node] = if let Some(i) = a[2].strip_prefix('w') { &u.widgets[i.parse::<usize>().unwrap()].nodes } else { &u.component(a[2].parse().unwrap()).unwrap().nodes };
    if let Some(r) = nodes.iter().find(|n| n.parent == 0) {
        println!("root [{}] {}x{}", r.id, r.w, r.h);
        walk(nodes, r.id as i32, 1);
    }
}
