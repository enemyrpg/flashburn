# AUR packaging

Scripts for building and smoke-testing the `flashburn-bin` Arch Linux package
inside a Docker container. They are adapted from Caligula's packaging scripts.

```sh
make dockerimage
docker run --rm -v "$PWD/out:/out" flashburn-aur-packager /out \
    --sha256sum <sha256 of the release binary> --pkgver <version> --pkgrel 1
```

The PKGBUILD downloads the binary from a GitHub release asset named
`flashburn-x86_64-linux` under the tag `v<version>`. No such release exists
yet, and nothing publishes to the AUR automatically, so treat this as a
starting point rather than a tested pipeline.
