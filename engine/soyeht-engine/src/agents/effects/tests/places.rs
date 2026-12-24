//! Which file a path of an agent leads to, and which places it may not reach.

use super::*;

/// The folder of a pane is the real one, and its agent may know the project by the link it is opened
/// through. The editor has the note open and not the other file; the last one is new.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_names_its_files_by_the_folder_or_by_a_link_to_it() {
    let mut agent = Asking::new().await;
    let project = agent.editor.project();
    fs::write(project.join("other.txt"), "first\n").unwrap();
    let link = agent.editor.root.join("link");
    soyeht_platform::fs::symlink(&project, &link).unwrap();
    for (folder, text) in [(&project, "by its folder\n"), (&link, "by the link\n")] {
        for name in ["note.txt", "other.txt", "new.txt"] {
            let asked = agent.asked.len();
            let path = folder.join(name);
            agent.ask(file_work::WRITE, json!({"path":path,"content":text}));
            agent.began(asked + 1);
            agent.let_go();
            assert_eq!(agent.answer(asked).unwrap()["result"], json!({}), "{name}");
            assert_eq!(fs::read_to_string(project.join(name)).unwrap(), text);

            agent.ask("fs/read_text_file", json!({"path":path}));
            agent.let_go();
            let read = agent.answer(asked + 1).unwrap();
            assert_eq!(read["result"]["content"], text, "{name}: {read}");
        }
    }
    let stored = agent.editor.core.editor.stored(&agent.file_id).unwrap();
    assert_eq!(stored.disk_text, "by the link\n", "the editor missed it");
}

/// A pane may have been stored with a link for its folder: that of a task has the path that the
/// worktree tool gave.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_whose_folder_is_stored_as_a_link_reads_and_writes_in_it() {
    let mut agent = Asking::new().await;
    let project = agent.editor.project();
    let link = agent.editor.root.join("link");
    soyeht_platform::fs::symlink(&project, &link).unwrap();
    let pane = agent.editor.core.panes.get_mut("agent").unwrap();
    pane.stored.pane.cwd = link.to_str().unwrap().into();
    for (asked, path) in [link.join("note.txt"), project.join("new.txt")]
        .into_iter()
        .enumerate()
    {
        agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
        agent.began(asked * 2 + 1);
        agent.let_go();
        agent.ask("fs/read_text_file", json!({"path":path}));
        agent.let_go();
        let read = agent.answer(asked * 2 + 1).unwrap();
        assert_eq!(read["result"]["content"], "mine\n", "{read}");
    }
}

/// The worktree of a task may lie in a `.git` folder, and the agent may name its files by that place.
/// A `.git` inside the worktree is refused as ever.
#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_lies_in_a_git_folder_is_written_by_both_its_names() {
    let mut agent = Asking::new().await;
    let real = agent.editor.root.join("repository/.git/worktrees/task");
    let link = agent.editor.root.join("task");
    fs::create_dir_all(real.join(".git")).unwrap();
    soyeht_platform::fs::symlink(&real, &link).unwrap();
    let pane = agent.editor.core.panes.get_mut("agent").unwrap();
    pane.stored.pane.cwd = link.to_str().unwrap().into();
    // The first one is asked before the engine knows where the folder is.
    for (asked, folder) in [&real, &real, &link].into_iter().enumerate() {
        let path = folder.join("new.txt");
        agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
        agent.began(asked + 1);
        agent.let_go();
        assert_eq!(agent.answer(asked).unwrap()["result"], json!({}));
    }
    for (asked, folder) in [(3, &real), (4, &link)] {
        let path = folder.join(".git/config");
        agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
        agent.settle();
        let refused = agent.answer(asked).unwrap();
        let code = &refused["error"]["code"];
        assert_eq!(*code, json!(write_refused("x").code), "{refused}");
    }
    assert!(!real.join(".git/config").exists());
}

/// The agent was given a place, and a link put there later does not take it to another one. A folder
/// that the pane is given instead is its own, as that of a task is.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_does_not_follow_its_folder_to_another_place() {
    let mut agent = Asking::new().await;
    let (project, note) = (agent.editor.project(), agent.note());
    let other = agent.editor.root.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("note.txt"), "other\n").unwrap();
    let read = |agent: &mut Asking, note: &Path| {
        let asked = agent.asked.len();
        agent.ask("fs/read_text_file", json!({"path":note}));
        agent.let_go();
        agent.answer(asked).unwrap()
    };
    assert_eq!(read(&mut agent, &note)["result"]["content"], "first\n");
    fs::rename(&project, agent.editor.root.join("moved")).unwrap();
    soyeht_platform::fs::symlink(&other, &project).unwrap();

    let refused_read = read(&mut agent, &note);
    agent.write("mine\n");
    agent.settle();
    for refused in [refused_read, agent.answer(2).unwrap()] {
        let code = &refused["error"]["code"];
        assert_eq!(*code, json!(write_refused("x").code), "{refused}");
        let told = refused["error"]["message"].as_str().unwrap();
        assert!(told.contains(project.to_str().unwrap()), "{told}");
        assert!(told.contains("in a new pane"), "{told}");
    }
    let kept = fs::read_to_string(other.join("note.txt")).unwrap();
    assert_eq!(kept, "other\n");

    let pane = agent.editor.core.panes.get_mut("agent").unwrap();
    pane.stored.pane.cwd = other.to_str().unwrap().into();
    let answer = read(&mut agent, &other.join("note.txt"));
    assert_eq!(answer["result"]["content"], "other\n", "{answer}");
}

/// The refusal says which folder the agent has, so that it can name its files by it.
#[cfg(unix)]
#[tokio::test]
async fn a_link_that_leads_out_of_the_folder_is_refused_by_every_spelling() {
    let mut agent = Asking::new().await;
    let (project, base) = (agent.editor.project(), agent.editor.root.clone());
    let (link, outside) = (base.join("link"), base.join("outside"));
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "private\n").unwrap();
    soyeht_platform::fs::symlink(&project, &link).unwrap();
    soyeht_platform::fs::symlink(&outside, project.join("out")).unwrap();
    for folder in [project.join("out"), link.join("out"), outside.clone()] {
        for (name, method) in [
            ("secret.txt", "fs/read_text_file"),
            ("secret.txt", file_work::WRITE),
            ("new.txt", file_work::WRITE),
        ] {
            let (asked, path) = (agent.asked.len(), folder.join(name));
            agent.go.send(()).unwrap();
            agent.ask(method, json!({"path":path,"content":"mine\n"}));
            agent.settle();
            let told = agent.answer(asked).unwrap()["error"]["message"].clone();
            let names_the_folder = told.as_str().unwrap().contains(project.to_str().unwrap());
            assert!(names_the_folder, "{method} {}: {told}", path.display());
        }
    }
    let secret = fs::read_to_string(outside.join("secret.txt")).unwrap();
    assert_eq!(secret, "private\n");
    assert!(!outside.join("new.txt").exists());
}

/// The write was decided for the file its path led to. It is not made in another place, whether the
/// editor has the file or not.
#[cfg(unix)]
#[tokio::test]
async fn a_write_whose_folder_becomes_a_link_to_another_one_is_refused() {
    for open in [true, false] {
        let mut agent = Asking::new().await;
        let project = agent.editor.project();
        for folder in ["notes", "second"] {
            fs::create_dir(project.join(folder)).unwrap();
            fs::write(project.join(folder).join("a.txt"), "first\n").unwrap();
        }
        if open {
            agent.editor.open("notes/a.txt", false);
        }
        let path = project.join("notes/a.txt");
        agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
        agent.began(1);
        fs::rename(project.join("notes"), project.join("moved")).unwrap();
        soyeht_platform::fs::symlink(project.join("second"), project.join("notes")).unwrap();
        agent.let_go();

        assert!(agent.told(0).contains("another place"), "{}", agent.told(0));
        let code = &agent.answer(0).unwrap()["error"]["code"];
        assert_eq!(*code, json!(write_refused("x").code));
        for folder in ["moved", "second"] {
            let kept = fs::read_to_string(project.join(folder).join("a.txt"));
            assert_eq!(kept.unwrap(), "first\n", "{folder}, open: {open}");
        }
    }
}

/// Such a path is judged by where it leads, not by the name in it.
#[tokio::test]
async fn a_git_folder_outside_the_folder_of_the_agent_is_refused_as_any_file_there() {
    let mut agent = Asking::new().await;
    let elsewhere = agent.editor.root.join("elsewhere/.git");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("config"), "[core]\n").unwrap();
    for (asked, name) in ["config", "hooks"].into_iter().enumerate() {
        let path = elsewhere.join(name);
        agent.ask(file_work::WRITE, json!({"path":path,"content":"mine\n"}));
        agent.settle();
        let told = agent.told(asked);
        assert!(told.contains("does not lead into the folder"), "{told}");
    }
    let kept = fs::read_to_string(elsewhere.join("config")).unwrap();
    assert_eq!(kept, "[core]\n");
    assert!(!elsewhere.join("hooks").exists());
}
