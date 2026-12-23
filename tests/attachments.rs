//! Files attached to entries, through this app's own way of opening, deleting
//! and saving. The window neither shows nor changes them, but it saves the
//! vaults of programs that do, and every entry has to keep its own.

use ferrispass::keepass::KeePassRepository;
use keepass::{
    Database, DatabaseKey,
    db::{Value, fields},
};

const PASSWORD: &str = "attachments-password";

#[test]
fn deleting_an_entry_for_good_leaves_the_files_of_the_others() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("vault.kdbx");
    let key = || DatabaseKey::new().with_password(PASSWORD);
    let contents = [("A", "first"), ("B", "second"), ("C", "third")];
    let mut db = Database::new();
    let ids = contents.map(|(title, contents)| {
        let mut root = db.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, title);
        let data = Value::unprotected(contents.as_bytes().to_vec());
        entry.add_attachment("scan.pdf", data);
        entry.id()
    });
    let mut file = std::fs::File::create(&path).expect("a file");
    db.save(&mut file, key()).expect("writes");
    drop(file);

    let mut vault = KeePassRepository::open_with_password(&path, PASSWORD).expect("opens");
    vault
        .delete_entry_permanent(&ids[0].to_string())
        .expect("deletes");
    vault.save_payload().save_to(&path).expect("saves");

    let mut file = std::fs::File::open(&path).expect("the file");
    let db = Database::open(&mut file, key()).expect("opens again");
    assert!(db.entry(ids[0]).is_none());
    assert_eq!(db.num_attachments(), 2, "the deleted file is gone as well");
    for at in [1, 2] {
        let entry = db.entry(ids[at]).expect("entry");
        let scan = entry.attachment_by_name("scan.pdf").expect("its file");
        assert_eq!(scan.data.get(), contents[at].1.as_bytes());
    }
}
