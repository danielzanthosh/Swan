# 5. Using Structs to Structure Related Data

## 5.1 Defining & Instantiating Structs

```swan
struct Rectangle {
width: Int,
height: Int,
}
```

## 5.2 & 5.3 Methods with impl

Define methods taking `self` (shared borrow) or `mut self` (mutable borrow):

```swan
impl Rectangle {
fn area(self) -> Int {
self.width * self.height
}

fn scale(mut self, factor: Int) {
self.width *= factor
self.height *= factor
}
}

fn main() {
mut r := Rectangle { width: 3, height: 5 }
print(r.area())   // 15
r.scale(2)
print(r.area())   // 60
}
```
