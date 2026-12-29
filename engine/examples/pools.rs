//! Pool example: bullets that expire. Run: cargo run -p angine-engine --example pools
use angine_engine::core::pool::{Pool, WhenFull};

struct Bullet {
    x: f32,
    ttl: u32,
}

fn main() {
    // Capacity is fixed here; nothing allocates after this line.
    let mut bullets: Pool<Bullet> = Pool::new(3, WhenFull::RecycleOldest);

    let first = bullets.spawn(Bullet { x: 0.0, ttl: 2 }).expect("capacity > 0");
    bullets.spawn(Bullet { x: 1.0, ttl: 5 });
    bullets.spawn(Bullet { x: 2.0, ttl: 5 });
    // Full: RecycleOldest drops the oldest bullet (`first`) and reuses its slot.
    bullets.spawn(Bullet { x: 3.0, ttl: 5 });
    assert!(bullets.get(first).is_none(), "stale handle returns None");

    for tick in 0..3 {
        for (_, b) in bullets.iter_mut() {
            b.x += 1.0;
        }
        // Despawn while iterating: use retain.
        bullets.retain(|_, b| {
            b.ttl = b.ttl.saturating_sub(1);
            b.ttl > 0 || b.x < 3.0
        });
        println!("tick {tick}: active {}", bullets.len());
    }
    let s = bullets.stats();
    println!("stats: active {} peak {} recycled {} rejected {}", s.active, s.peak, s.recycled, s.rejected);
}
