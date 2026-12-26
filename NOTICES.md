# Licensing and provenance

The [MIT license](LICENSE) covers the NoraSector scanner backend, web application, setup tools, documentation and examples contributed to this repository, except where a separate license or notice applies.

[Turbine](turbine/) is a separate receiver distributed under [GPL-3.0-or-later](turbine/LICENSE). The source was imported from Rust Turbine revision `17ea22ec458c7a4a24b02ce8fd30f0742fc4d9c5`. The home integration and receiver tests in that directory are under the same GPL terms. See the [receiver credits](turbine/README.md#license-and-attribution), the [patent notice](turbine/README.md#patent-notice) and the notices in the vocoder tables and TDMA implementation. Preserve those notices when redistributing the receiver.

The [TaggedOpusFrame schema](protocol/opus_frame.proto) is an unchanged copy of [norasector/turbine-common at 6fe1c1be582b](https://github.com/norasector/turbine-common/blob/6fe1c1be582b70a2d4bbfaf5acb5485902f5506e/protobuf/opus_frame.proto). The [Apache License 2.0](protocol/LICENSE) applies to this schema. Both Rust programs implement the wire format directly. Neither depends on the Go module or its generated bindings.

The default scanner image contains no Turbine code. Turbine has its own Cargo manifest, executable and image. It sends audio via UDP and uploads recordings over HTTP. A compatible external receiver can provide the same inputs.

Dependencies and container base images retain their own licenses. The Cargo and npm lockfiles identify the versions used to build each component. Keep the applicable third-party notices with binary releases. Map tiles, recordings, imported talkgroups and local GIS data are separate from the example data in this repository.
