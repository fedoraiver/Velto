use super::Client;
use serde_json::json;
use std::{net::TcpListener, thread, time::Duration};
use tungstenite::Message;

#[test]
fn ara_edit_waits_for_checkpoint_and_restores_the_session_timeout() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let worker = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut server = tungstenite::accept(stream).unwrap();
        for action in ["remove", "save"] {
            let msg = server.read().unwrap();
            let request: serde_json::Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
            assert_eq!(request["op"], "edit_ara_clip");
            assert_eq!(request["action"], action);
            // Start the delay only after the request has reached the server.
            thread::sleep(Duration::from_millis(350));
            let reply = if action == "remove" {
                r#"{"ok":true}"#
            } else {
                "invalid JSON"
            };
            server.send(Message::text(reply)).unwrap();
        }
    });
    let mut client = Client::connect(port).unwrap();
    let socket = client.0.get_ref();
    socket
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let previous = socket.read_timeout().unwrap();
    let edit =
        |action| json!({"op":"edit_ara_clip","clip_uid":"track:clip","action":action,"revision":1});
    assert_eq!(client.request(edit("remove")).unwrap()["ok"], true);
    assert_eq!(client.0.get_ref().read_timeout().unwrap(), previous);
    assert!(client.request(edit("save")).is_err());
    assert_eq!(client.0.get_ref().read_timeout().unwrap(), previous);
    worker.join().unwrap();
}
