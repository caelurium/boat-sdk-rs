# Changelog

## [0.8.0](https://github.com/caelurium/boat-sdk-rs/compare/v0.7.0...v0.8.0) (2026-12-16)


### Features

* **agents:** send prompts and read conversations through the owner relay ([94a1999](https://github.com/caelurium/boat-sdk-rs/commit/94a19990c169a78e9d2594249c7bb263c8919136))
* **agents:** send prompts and read conversations through the owner relay ([9945a9d](https://github.com/caelurium/boat-sdk-rs/commit/9945a9d6476196f15866343354b34c220f710b29))
* **keys:** activate customer identities and reseal account environments ([db3af15](https://github.com/caelurium/boat-sdk-rs/commit/db3af15f53bd2ec66ca2405a602495ed7ef8d3b5))
* **keys:** activate customer identities and reseal account environments ([111f603](https://github.com/caelurium/boat-sdk-rs/commit/111f60392e0bd86e4843bd9c6cd004d83099ec19))
* **keys:** decrypt API responses and answer bounded key challenges ([c43b923](https://github.com/caelurium/boat-sdk-rs/commit/c43b923ffc094d9306b931909e6fe1863baeecf6))
* **keys:** decrypt API responses and answer bounded key challenges ([946c43a](https://github.com/caelurium/boat-sdk-rs/commit/946c43af155ea0b3b5691fb5e86ee33cb0d6224e))
* **keys:** deliver restore keys through the attested sandbox relay ([79710a5](https://github.com/caelurium/boat-sdk-rs/commit/79710a55f33703a6e27699b9a71693f7ff8e87e8))
* **keys:** deliver restore keys through the attested sandbox relay ([df75de9](https://github.com/caelurium/boat-sdk-rs/commit/df75de9493050fe44ddadd93c9105a037708b103))
* **keys:** derive and verify Boat owner bindings ([5faa74f](https://github.com/caelurium/boat-sdk-rs/commit/5faa74fda9aa15ef674e38801b3d4660c3c0fe5c))
* **keys:** derive and verify Boat owner bindings ([6140af9](https://github.com/caelurium/boat-sdk-rs/commit/6140af9768b2dc2b9198fe0f6b138f5456538b2c))
* **keys:** open age-wrapped Boat values locally ([a673814](https://github.com/caelurium/boat-sdk-rs/commit/a67381406ad3873de7c9d867c0e1c6cf2a8416ae))
* **keys:** open age-wrapped Boat values locally ([21fd7f8](https://github.com/caelurium/boat-sdk-rs/commit/21fd7f896423b4b2c43632fc87b1f51814dc7ba3))
* **keys:** push provider credentials and environments over the owner relay ([f63b0f7](https://github.com/caelurium/boat-sdk-rs/commit/f63b0f7844bf5adb8ad08901117b24ec0810e7ce))
* **keys:** push provider credentials and environments over the owner relay ([57516b7](https://github.com/caelurium/boat-sdk-rs/commit/57516b7a58d160e8d15f339be237d03977346dde))
* **keys:** recover data held by retired identities ([9d3b9e5](https://github.com/caelurium/boat-sdk-rs/commit/9d3b9e5982f785934e8ff69814ae6628a3993d4c))
* **keys:** recover data held by retired identities ([a59a89e](https://github.com/caelurium/boat-sdk-rs/commit/a59a89eba9a16685a1c7d1d1b654f03e3489e531))
* **keys:** resume rotation and return data to Boat-managed encryption ([a63bcb0](https://github.com/caelurium/boat-sdk-rs/commit/a63bcb0e512155b0b0039031da4cd4f78118fdd2))
* **keys:** resume rotation and return data to Boat-managed encryption ([a698d8f](https://github.com/caelurium/boat-sdk-rs/commit/a698d8fe17263fa85457054a5b534badc90328e7))
* **keys:** seal sandbox provisioning and environment updates ([ee9d9d0](https://github.com/caelurium/boat-sdk-rs/commit/ee9d9d00930190775a1e66c6b9597750535df44d))
* **keys:** seal sandbox provisioning and environment updates ([4975cb8](https://github.com/caelurium/boat-sdk-rs/commit/4975cb8ff557149dc9f12ad3fb55a00e8c27daa0))
* **keys:** support pinned clients and environment target discovery ([6b10883](https://github.com/caelurium/boat-sdk-rs/commit/6b1088310c3f1fdc90ef5e192d2f73af507f8f95))
* **keys:** support pinned clients and environment target discovery ([911b1a3](https://github.com/caelurium/boat-sdk-rs/commit/911b1a31c98013f164da3a60136e9f4a0f3c6cbc))
* **keys:** verify account pins and forget a lost key ([c5fa4a0](https://github.com/caelurium/boat-sdk-rs/commit/c5fa4a0314108dcbf8bb43e9ff5ad20975fc597f))
* **keys:** verify account pins and forget a lost key ([0dc491f](https://github.com/caelurium/boat-sdk-rs/commit/0dc491f7bd9e7abcef71a289e458aaddf5f5dda7))
* **snapshots:** open authenticated customer snapshot frames locally ([1205ef0](https://github.com/caelurium/boat-sdk-rs/commit/1205ef01dd156e26e64aa52d487926312eaa0776))
* **snapshots:** open authenticated customer snapshot frames locally ([dee8ef0](https://github.com/caelurium/boat-sdk-rs/commit/dee8ef0e9b73e30951048bbfc55b54bac1617b15))


### Bug Fixes

* **keys:** decode sealed environment file lists and preserve log bytes ([969bd3b](https://github.com/caelurium/boat-sdk-rs/commit/969bd3b43676ede12b385cf335a69297847b27d6))
* **keys:** decode sealed environment file lists and preserve log bytes ([f4f2335](https://github.com/caelurium/boat-sdk-rs/commit/f4f2335d0a6c630c3f21e683539744c6eb392b03))

## [0.7.0](https://github.com/caelurium/boat-sdk-rs/compare/v0.6.0...v0.7.0) (2026-12-06)


### Features

* **auth:** accept delegated Boat access tokens ([01e147e](https://github.com/caelurium/boat-sdk-rs/commit/01e147e8127ec778bea28285e462b5434f76d270))
* **oauth:** refresh and revoke delegated grants explicitly ([c04be53](https://github.com/caelurium/boat-sdk-rs/commit/c04be53ef70aae13aa4b90dc24dfa91f580c8db7))
* **oauth:** refresh and revoke delegated grants explicitly ([6282179](https://github.com/caelurium/boat-sdk-rs/commit/6282179f5300d69e9f0a2a379cb9fa2b9637a985))
* **oauth:** support sign in with Boat using S256 PKCE ([40978a8](https://github.com/caelurium/boat-sdk-rs/commit/40978a80999abaa1bf03d9478c060793f2012417))

## [0.6.0](https://github.com/caelurium/boat-sdk-rs/compare/v0.5.0...v0.6.0) (2026-11-19)


### Features

* **agents:** fetch the public provider model catalogue ([bd325af](https://github.com/caelurium/boat-sdk-rs/commit/bd325afd914fa34c91a5b977f040d4c978cc7807))
* **agents:** fetch the public provider model catalogue ([9a53581](https://github.com/caelurium/boat-sdk-rs/commit/9a5358197ecca318b6e64cff8aed057bf3a540c4))

## [0.5.0](https://github.com/caelurium/boat-sdk-rs/compare/v0.4.0...v0.5.0) (2026-11-18)


### Features

* **account:** add account, environment, and credential management ([b5201de](https://github.com/caelurium/boat-sdk-rs/commit/b5201de28be897cf48b1e14f41f38b48dad9892c))
* **account:** add account, environment, and credential management ([7d538cf](https://github.com/caelurium/boat-sdk-rs/commit/7d538cfb055247eb7c9c5598b6556bd8c6dbd0b6))

## [0.4.0](https://github.com/caelurium/boat-sdk-rs/compare/v0.3.0...v0.4.0) (2026-11-18)


### Features

* **agents:** add prompt management and resumable event feeds ([58545f6](https://github.com/caelurium/boat-sdk-rs/commit/58545f6d14d70eb2046153843fe342e7754706f5))
* **agents:** add prompt management and resumable event feeds ([e818881](https://github.com/caelurium/boat-sdk-rs/commit/e81888111265c212f4555e522e49802ffb3a54d6))

## [0.3.0](https://github.com/caelurium/boat-sdk-rs/compare/v0.2.0...v0.3.0) (2026-11-18)


### Features

* **sandbox:** add files, snapshots, and access APIs ([f4ae601](https://github.com/caelurium/boat-sdk-rs/commit/f4ae60134c45fcbb4462a4d206c9edd0963ef98f))

## [0.2.0](https://github.com/caelurium/boat-sdk-rs/compare/v0.1.0...v0.2.0) (2026-11-18)


### Features

* **commands:** support command execution and process management ([3d4113b](https://github.com/caelurium/boat-sdk-rs/commit/3d4113bc8f6eaab56ce1eb5dc26d8f1f28570028))
* **commands:** support execution, streaming, and process history ([f36a10c](https://github.com/caelurium/boat-sdk-rs/commit/f36a10c561ccdee4352d56c296614ab3fd2345d0))
