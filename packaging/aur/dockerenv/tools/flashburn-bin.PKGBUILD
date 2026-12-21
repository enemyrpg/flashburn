# pkgver, pkgrel, and sha256sums are inserted by script.

pkgname=flashburn-bin
pkgdesc="A lightweight, user-friendly disk imaging tool"
url="https://github.com/enemyrpg/flashburn"
license=("GPL-3.0")
arch=("x86_64")
provides=("flashburn")
conflicts=("flashburn")
source=("https://github.com/enemyrpg/flashburn/releases/download/v$pkgver/flashburn-$CARCH-linux")

package() {
    mv flashburn-x86_64-linux flashburn
    install -Dm755 flashburn -t "$pkgdir/usr/bin"
}
