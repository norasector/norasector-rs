# Licensing and provenance

The [MIT license](LICENSE) covers the NoraSector scanner backend, web application, setup tools, documentation and examples contributed to this repository, except where a file carries a separate notice.

[Turbine](turbine/) is a separate receiver distributed under [GPL-3.0-or-later](turbine/LICENSE). The source was imported from Rust Turbine revision `b7bb63610e66a036bf60f1b270ae6e91036c22d6`. The home integration and receiver tests in that directory are under the same GPL terms. See the [receiver credits](turbine/README.md) and notices in the vocoder tables and TDMA implementation. Preserve those notices when redistributing the receiver.

The default scanner image contains no Turbine code. Turbine has its own Cargo manifest, executable and image. It sends audio via UDP and uploads recordings over HTTP. A compatible external receiver can provide the same inputs.

Dependencies and container base images retain their own licenses. The Cargo and npm lockfiles identify the versions used to build each component. Keep the applicable third-party notices with binary releases. Map tiles, recordings, imported talkgroups and local GIS data are separate from the example data in this repository.
