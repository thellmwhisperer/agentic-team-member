use super::*;

pub fn run(args: &[String]) -> Res {
    let root = root()?;
    if args[0] == "monotonic" {
        let (server, _) = empty(root.clone());
        let server = Arc::new(server);
        let mut state = server.state.lock().unwrap();
        for i in 1..=201 {
            state.jobs.push(Live::new(json!({"run":format!("issue-{i}"),"outcome":if i==201{"passed"}else{"running"},"started":now(),"ended":if i==201{now()}else{ZERO.to_string()}})));
        }
        server.save(&mut state);
        drop(state);
        let saved = history(&root)?;
        assert_eq!(saved.len(), 200);
        assert_eq!(saved.last().unwrap().out()["run"], "issue-200");
        let sha = git(&root, &["rev-parse", "main"])?;
        let reply = server.start(json!({"args":args[1..],"base_sha":sha}))?;
        let job = server.state.lock().unwrap().jobs.last().unwrap().clone();
        let (_data, timeout) = job
            .changed
            .wait_timeout_while(job.data.lock().unwrap(), Duration::from_secs(90), |d| {
                !d.published
            })
            .unwrap();
        assert!(!timeout.timed_out());
        println!("{}", line(&reply));
        return Ok(());
    }
    if args[0] == "nosocket" {
        let (server, _) = empty(root.clone());
        let server = Arc::new(server);
        let sha = git(&root, &["rev-parse", "main"])?;
        server.start(json!({"args":args[1..],"base_sha":sha}))?;
        let job = server.state.lock().unwrap().jobs[0].clone();
        let (data, timeout) = job
            .changed
            .wait_timeout_while(job.data.lock().unwrap(), Duration::from_secs(60), |d| {
                !d.published
            })
            .unwrap();
        assert!(!timeout.timed_out());
        assert_eq!(data.out["outcome"], "passed", "{}", data.out);
    }
    for job in history(&root)? {
        println!("{}", line(&job.out()))
    }
    Ok(())
}
