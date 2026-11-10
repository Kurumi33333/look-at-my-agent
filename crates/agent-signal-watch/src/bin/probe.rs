use agent_signal_watch::Watcher;
use std::time::Duration;

fn main() {
    let mut w = Watcher::new();
    let once = std::env::args().any(|a| a == "--once");
    let rounds = if once { 1 } else { 3 };
    for i in 0..rounds {
        let views = w.poll();
        println!("--- poll {} : {} sessions ---", i + 1, views.len());
        for v in &views {
            println!(
                "{:?}\t{}\t{}\t{}\t{}",
                v.provider,
                v.session_id,
                if v.cwd.is_empty() { "-" } else { &v.cwd },
                format!("{:?}", v.status),
                v.evidence
            );
        }
        if !once {
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}
