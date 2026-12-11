# Changelog

## [0.2.0](https://github.com/SaraVieira/android-zap/compare/android-zap-v0.1.0...android-zap-v0.2.0) (2026-12-11)


### Features

* **app:** add menu bar tray, commands and app icons ([7f4cfbb](https://github.com/SaraVieira/android-zap/commit/7f4cfbb7e74e8b900fd695415ff34791e1d30ac0))
* **core:** add DeviceFs trait and transport types ([bf0f681](https://github.com/SaraVieira/android-zap/commit/bf0f6819d366ad809bd5994d18975f37d9c24424))
* **core:** add DeviceManager to connect, mount and eject phones ([17a8bf4](https://github.com/SaraVieira/android-zap/commit/17a8bf4a5aa061dd559b327c29aba576d879640b))
* **core:** add in-memory FakeDeviceFs for tests ([d840162](https://github.com/SaraVieira/android-zap/commit/d840162d2be854e8005c57ba2d54074f33927f65))
* **core:** add USB scan, ADB key, volume names and config ([35e389c](https://github.com/SaraVieira/android-zap/commit/35e389c327f8f2260c1e52c4d027d303d41eaf25))
* **core:** implement DeviceFs over ADB USB ([4a2ff54](https://github.com/SaraVieira/android-zap/commit/4a2ff54ebd6c54d1875ecb9fc0be2a76bfcce026))
* **core:** mount ZapFs over localhost NFS with mount_nfs ([21bf763](https://github.com/SaraVieira/android-zap/commit/21bf7633fc8d8143d8917aa3ff390764cb809809))
* **core:** parse toybox stat output and shell errors ([1d934d8](https://github.com/SaraVieira/android-zap/commit/1d934d86b43eefe6b5eba1bee7df5fd9d717befb))
* keep Android's media index in sync after uploads, renames and deletes ([a3ca2f9](https://github.com/SaraVieira/android-zap/commit/a3ca2f935e457389187326a1b4a57a73f13df693))
* mount SD cards as separate drives ([ae1d578](https://github.com/SaraVieira/android-zap/commit/ae1d5787d20c8f82e7e7a52bcfa257f952b990e9))
* **ui:** add device list, settings and setup guide ([bcb619a](https://github.com/SaraVieira/android-zap/commit/bcb619aa7c7e6a643d48d2cbfdf048b67e1b421b))
* **vfs:** add stable fileid to path map ([38e14b4](https://github.com/SaraVieira/android-zap/commit/38e14b42393b9113b66c49a5a19819dbeca7b5da))
* **vfs:** add subtree queries to WriteBack ([d17c32e](https://github.com/SaraVieira/android-zap/commit/d17c32e1440d8bffd15527e1d0593c2da2ffaa3f))
* **vfs:** buffer writes locally and push when idle ([c3c5f4d](https://github.com/SaraVieira/android-zap/commit/c3c5f4dad7ef4686763a4cefd099ecc17ef4e5ea))
* **vfs:** cache directory listings with a TTL ([387f6e8](https://github.com/SaraVieira/android-zap/commit/387f6e8c53c6add25d202fdcfae7da5cacf8c0da))
* **vfs:** implement NFS filesystem over DeviceFs ([23ed729](https://github.com/SaraVieira/android-zap/commit/23ed7292cc950239b7e7a0dac30c511998f906d9))
* **vfs:** keep Mac junk files in memory, off the phone ([23b0d07](https://github.com/SaraVieira/android-zap/commit/23b0d07f358f3a9949cbc32a9ba0e0145004a6bc))
* **vfs:** mark orphaned uploads so stale pushes get cleaned up ([706e6bd](https://github.com/SaraVieira/android-zap/commit/706e6bd6b77e1cf17e06a9d51c213ee0461f834d))
* **vfs:** stream large files with a background download ([92e66da](https://github.com/SaraVieira/android-zap/commit/92e66daade75af3ff0fb07821b4db4fe84deeed9))


### Bug Fixes

* **app:** unmount on every quit path and harden the tray ([a3d6fa8](https://github.com/SaraVieira/android-zap/commit/a3d6fa893b277b325fc8516ab826dbda49abeb52))
* **core:** compare canonical paths against the mount table ([9cd3a1f](https://github.com/SaraVieira/android-zap/commit/9cd3a1f1c08dd9ca8566c315936ffec1e198db7b))
* **core:** detect shell and push failures in AdbFs ([3f80070](https://github.com/SaraVieira/android-zap/commit/3f800707b2eecb58742e5df2345a3f7df82ac0a1))
* **core:** generate the ADB key safely and save config atomically ([63983c1](https://github.com/SaraVieira/android-zap/commit/63983c1156008253d9357bc35035d4922b913daf))
* **core:** guard teardowns, bound shutdown and back off auth prompts ([03bfa52](https://github.com/SaraVieira/android-zap/commit/03bfa52ab18533d2e4261065bc0041ad73b5e00b))
* **core:** harden mounting, eject and stale-mount cleanup ([dda27da](https://github.com/SaraVieira/android-zap/commit/dda27da63667c54d8db0d63db746ffa3d710ccee))
* **core:** make FakeDeviceFs rename and deny behave like a real filesystem ([2c07ccb](https://github.com/SaraVieira/android-zap/commit/2c07ccb17068d6db4efcaf562b05f1a48042fb84))
* **core:** parse the real trailer format and harden range-read fallback ([97cfcd7](https://github.com/SaraVieira/android-zap/commit/97cfcd7f9a516643996aa14f3ee9588e421e05d8))
* **core:** prevent overlapping mount and eject in DeviceManager ([a968d44](https://github.com/SaraVieira/android-zap/commit/a968d44434adcd71641abb8d507b7bb855ee58e3))
* **core:** read unaligned ranges via aligned blocks on old toybox ([ae168e5](https://github.com/SaraVieira/android-zap/commit/ae168e5122209a1ef2e38f1dc5011e402ccc77b6))
* **core:** write config atomically ([308133d](https://github.com/SaraVieira/android-zap/commit/308133dbed334298212ce5640342ee8f284b0065))
* **ui:** handle failures and startup races in the settings window ([381ad39](https://github.com/SaraVieira/android-zap/commit/381ad39a971297bb228551b2193630c388b0667c))
* **vfs:** bound overlay writes and harden junk path checks ([b31e165](https://github.com/SaraVieira/android-zap/commit/b31e165aeb21e7fb41ef29d044728ef685705475))
* **vfs:** debounce media scans through one scanner per volume ([fb2cbc0](https://github.com/SaraVieira/android-zap/commit/fb2cbc0f76921dae239200e576e7073115034454))
* **vfs:** drop stale descendant ids on forget and rename ([bca6a57](https://github.com/SaraVieira/android-zap/commit/bca6a5715d6c9b0498751b4b2983f954bd105ab1))
* **vfs:** make background downloads cancellable and bounded ([78af523](https://github.com/SaraVieira/android-zap/commit/78af523843d0852c8fc8bdefa0fd5399e120faa5))
* **vfs:** make slow-pull tests runtime-independent and cancel pulls on drop ([23e89d0](https://github.com/SaraVieira/android-zap/commit/23e89d061ebfbcefd22496cea65a9b9e9f353228))
* **vfs:** serialize first writes and namespace changes in ZapFs ([16e2fd5](https://github.com/SaraVieira/android-zap/commit/16e2fd58fa9d68ddd9d403df14c7bbeff0c326cb))
* **vfs:** track in-flight uploads per path in WriteBack ([aa30980](https://github.com/SaraVieira/android-zap/commit/aa30980aa81c4903c56c9fa04b4e8b64872246dd))
