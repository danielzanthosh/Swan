# 21. Final Project: Building a TCP / HTTP Web Server

Using `std.net.tcp_listen`, `tcp_accept`, `tcp_read`, and `tcp_write`, you can build a working HTTP server in pure Swan:

```swan
import std/net

fn handle_client(peer: Int) {
_ := net.tcp_read(peer, 1024)
resp := "HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\nHello, Swan!"
_ := net.tcp_write(peer, resp)
net.tcp_close(peer)
}

fn main() {
match net.tcp_listen("127.0.0.1", 7878) {
Ok(srv) => {
print("Listening on http://127.0.0.1:7878")
loop {
match net.tcp_accept(srv) {
Ok(peer) => {
_ := async { handle_client(peer) }
}
Err(e) => {
print("Accept error: \(e)")
break
}
}
}
net.tcp_close(srv)
}
Err(e) => print("Bind error: \(e)"),
}
}
```
