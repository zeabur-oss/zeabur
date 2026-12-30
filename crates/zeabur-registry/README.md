# zeabur-registry

Reading an image's configuration from its registry, and pushing an uploaded folder to the build
registry, over the OCI distribution API [oci-distribution].

The manifest, the platform's manifest when that is an index [oci-index], then the configuration
blob [oci-config]. `zeabur_model::image` reads the image name. A registry that answers `401` names how to authenticate in
`WWW-Authenticate`: a bearer token from its token service, which Docker Hub, GitHub and Quay
hand out without credentials for public images
[docker-token], or Basic.

[oci-distribution]: https://github.com/opencontainers/distribution-spec/blob/v1.1.1/spec.md
[oci-index]: https://github.com/opencontainers/image-spec/blob/v1.1.1/image-index.md
[oci-config]: https://github.com/opencontainers/image-spec/blob/v1.1.1/config.md
[docker-token]: https://distribution.github.io/distribution/spec/auth/token/

- `inspect` returns the platform, digest, exposed ports and user of an image, or why it could not
  be read (`Unreadable`).
- `push::Pusher` pushes a folder as an OCI artifact in chunks, to the registry that an
  administrator set and nowhere else.
- `Transport` sends the `GET`s; the implementation for `zeabur_http::Https` is provided. The
  `fake` feature adds a registry in memory for tests.
