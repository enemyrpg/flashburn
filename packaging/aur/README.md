# AUR packaging

The published Arch Linux package is
[`flashburn`](https://aur.archlinux.org/packages/flashburn), which builds
flashburn from the source tarball of a release tag. Its `PKGBUILD` lives in
the package's own AUR repository (`ssh://aur@aur.archlinux.org/flashburn.git`),
not here.

For a new release: tag `v<version>` in this repository, then in the AUR
repository set `pkgver`, reset `pkgrel` to 1, run `updpkgsums` and
`makepkg --printsrcinfo > .SRCINFO`, test with `makepkg -f`, commit and push.

## Unused: `flashburn-bin`

The files in this directory are inherited from Caligula and are **not used**.
They build and smoke-test a `flashburn-bin` package, which installs a prebuilt
binary, inside a Docker container:

```sh
make dockerimage
docker run --rm -v "$PWD/out:/out" flashburn-aur-packager /out \
    --sha256sum <sha256 of the release binary> --pkgver <version> --pkgrel 1
```

That PKGBUILD downloads the binary from a GitHub release asset named
`flashburn-x86_64-linux` under the tag `v<version>`. flashburn's releases do
not include such an asset, and no `flashburn-bin` package is published, so
treat these scripts as a starting point rather than a tested pipeline.
