# GNS3 project import and export notes

`GET /v3/projects/{project_id}/export` writes a `.gns3project` archive. Without
`gns3_version` it targets GNS3 2.2 (topology revision 9, which GNS3 3.x upgrades
on load); `gns3_version=3.1` writes the native 3.1 format (revision 10).
`GET /v3/projects/{project_id}/gns3file` returns the 3.1 topology document.

## Carried through a round trip

- Node appearance and port naming at the node top level: `label`, `symbol`,
  `width`, `height`, `first_port_name`, `port_name_format`, and
  `port_segment_size`. On export, built-in GNS3 template/default names are
  written as `:/symbols/<name>.svg` using GNS3's canonical filename casing (for
  example `pbx`/`PBX` emit `:/symbols/PBX.svg`, `pix_firewall` emits
  `:/symbols/PIX_firewall.svg`, and `Router.svg`/`ROUTER.SVG` resolve to the
  shipped `router.svg` when no uploaded custom symbol matches; the legacy `pc`
  alias and `pc.svg` map to the shipped `computer.svg` icon). A dotted name
  whose suffix is not a known image extension (for example `custom_1.2`) gets
  `.svg` appended instead of being treated as having an extension. Stored
  symbols matching an uploaded custom symbol ID from the controller symbol
  library are preserved as that exact, case-sensitive relative filename, even
  when the extension is a known image type or the stem matches a built-in name.
  For example, when `Router.svg` has been uploaded, a node symbol `Router.svg`
  exports as `Router.svg`; a differently cased `router.svg` does not match that
  custom ID and still exports as `:/symbols/router.svg`. Without an exact
  uploaded custom ID match, other `.svg` names remain custom relative IDs, and
  relative custom paths that include a directory are preserved; a non-SVG
  custom image whose stem matches a built-in name (for example `Router.png` or
  `Switch.jpg`) stays a custom relative filename and is not rewritten into
  `:/symbols/`. Template-provided symbols follow the same uploaded custom-ID
  precedence when a node has no stored symbol; without an exact upload, built-in
  template symbols and node-type defaults keep the canonical built-in mapping.
  Existing `:/symbols/...` values and absolute file
  paths (POSIX and Windows drive paths) are left unchanged. Empty or
  whitespace-only stored values are treated as missing and fall back to the
  matching template symbol (resolved by the original app template ID before
  built-in node IDs are mapped, with empty or whitespace template values also
  treated as missing) or the node-type default. `label` is written as stored,
  but GNS3's node `Label` setter always replaces `label.text` with the node name
  when the project is loaded (and centers the label), so custom label text does
  not survive a GNS3 load.
- Docker and QEMU `custom_adapters` stays a top-level node field (GNS3
  `NodeBase` defines it there) and is not kept in `properties`; it round-trips
  at the top level for both editions. Legacy files that still store
  `custom_adapters` under `properties` are migrated on import normalization and
  export conversion: a non-empty top-level value wins, while a missing, null,
  or empty top-level array takes a non-empty nested value. The nested copy is
  removed after migration so it is neither exported twice nor dropped when
  GNS3 3.1 writes its default empty top-level array. A null top-level
  `custom_adapters` is normalized to absent once the nested fallback has run,
  including when the nested value is absent or empty, so Docker and QEMU
  import do not reject the null value.
- Top-level `aux_type` is emitted for GNS3 3.1 only, on nodes that have it
  (Docker, QEMU, Dynamips, IOU). GNS3 2.2's `Node` has no `aux_type` attribute and
  its compute create schemas reject an `aux_type` property, so 2.2 exports omit
  it. Docker and Dynamips accept `none`, `telnet`, and `ssh` (GNS3's Docker
  `AuxType` and Dynamips console domain are restricted to those three). QEMU
  accepts `none`, `telnet`, `ssh`, `vnc`, `spice`, and `spice+agent`, matching
  GNS3's `QemuConsoleType`. GNS3 3.1's top-level node schema uses the broader
  `ConsoleType` domain.
- GNS3 3.1 node `tags` at the node top level (they are omitted from a 2.2 export,
  whose schema does not define them).
- GNS3 3.1 link `show_filters_icon` and `markers`, including non-default values
  (omitted from a 2.2 export; see below).
- Node-specific properties for the supported editable runtimes, filtered to each
  GNS3 edition's schema (`Docker`, `QEMU`, `Dynamips`, `IOU`, `VPCS`, built-in
  switch/hub/NAT, Cloud, frame relay switch, and ATM switch allowlists). Top-level
  node `usage` is exported as `properties.usage` for Docker, QEMU, Dynamips, and
  IOU in both editions, and for VPCS, switch, hub, NAT, Cloud, frame relay switch,
  and ATM switch in 3.1 only because GNS3 2.2's compute schemas for those types
  reject `usage` (see below). Frame relay switch and ATM switch keep their
  `mappings` property in both editions. The unsupported/app-only parts of that set
  are listed below.
- GNS3 3.1 switch `stp` is preserved in the switch properties; it is omitted
  from a 2.2 export. The app preserves the setting in the file but its switch
  runtime does not enforce STP; the loop guard takes effect only when the lab is
  opened in GNS3.
- GNS3 IOU `startup_config_content` and `private_config_content` map to the app's
  IOU `startup_config` and `private_config` on import, and back on export.
  Dynamips uses the same mapping. The app's canonical values always win over a
  stale `startup_config_content`/`private_config_content` copy on export, and
  import overwrites a stale canonical key with the GNS3 content.
- QEMU image fields are packaged under `images/QEMU/` when `include_images=true`
  and remapped on import. The shared image-field list covers `hda`-`hdd` disk
  images, their `*_disk_image_backing_file` fields, the first and second CD-ROM
  images (`cdrom_image` and `cdrom_image2`/`cdrom2_image`), `bios_image`,
  `kernel_image`, and `initrd`. On import a qcow2 backing file is accepted only
  when its header names a simple basename that is also present in the same
  archive; absolute paths, URLs, parent traversal, external data files, VMDK
  extent descriptors, self-references, and backing cycles are rejected. On
  export every packaged qcow2 header is checked the same way: unsafe, non-simple,
  or missing backing references fail the export, and a backing file present
  beside its child image is added to the archive under its simple basename even
  when no node property names it. An absolute backing path (for example, an
  overlay created with `qemu-img create -b /abs/base.qcow2`) is rejected because
  the packaged archive must resolve backing files by simple basename; rebase the
  overlay with `qemu-img rebase -u -b <basename>` onto a base in the QEMU image
  directory, or export without images.
- **Qcow2 backing-file collisions are rejected, not rewritten.** On import or
  export, if a qcow2 image is backed by another packaged image and the backing
  image would be renamed because a different file with the same basename already
  exists (or was already packaged), the operation fails with a conflict error
  naming the image and backing file. This includes a backing file added only
  because a packaged header names it. The app does not rewrite qcow2 backing
  headers, so accepting the collision would leave the header pointing at the
  wrong base image.

## Edition differences

Default 2.2 export uses GNS3 2.2 schemas; `gns3_version=3.1` uses GNS3 3.1
schemas. The 3.1-only fields below are deliberately omitted from a 2.2 export
because the 2.2 schemas do not define them:

- Top-level node `aux_type`.
- Top-level node `tags`.
- Top-level node `usage` for `vpcs`, `ethernet_switch`, `ethernet_hub`, `nat`,
  `cloud`, `frame_relay_switch`, and `atm_switch`: GNS3 2.2's compute create
  schemas for those types reject `properties.usage`, while Docker, QEMU,
  Dynamips, IOU, and all 3.1 schemas define it. Frame relay switch and ATM switch
  `mappings` are kept in both editions.
- Link `show_filters_icon` and `markers`.
- Ethernet switch property `stp`.
- Docker properties `memory`, `cpus`, `extra_configs`, `privileged`, and
  `startup_config_content`.
- QEMU properties `maxcpus`, `startup_media_profile`, `cdrom_interface`, the
  second CD-ROM (`cdrom2_image`, `cdrom2_image_md5sum`, `cdrom2_interface`), and
  all four `*_disk_image_backing_file` fields.

Because QEMU image packaging runs after edition conversion, the second CD-ROM is
packaged on a 3.1 export but is not included in a 2.2 export where its fields
are dropped. Standalone `*_disk_image_backing_file` properties are likewise
dropped from a 2.2 topology, though a backing file named by a packaged qcow2
header is still included on both editions so the backing chain stays valid. The
first CD-ROM, primary/secondary disks, `bios_image`, `kernel_image`, and
`initrd` are packaged for both editions. The QEMU `bios_image`,
`kernel_image`, and `initrd` properties are in the 2.2 allowlist, so firmware
does survive a 2.2 round trip.

Conversely, QEMU `legacy_networking` is in the 2.2 allowlist but was removed from
GNS3 3.1's `QemuBase`, so it is omitted from a 3.1 export.

## Intentionally not exported

- **Secrets and app-only fields.** `config_export_command`,
  `config_export_username`, and `config_export_password` are never written to an
  exported file, and neither are `runtime_*` fields, Support Nexus-only fields,
  or other credential-shaped keys. The app keeps these locally; GNS3 receives a
  file without them. Unknown/appliance node types also pass through this
  app-only/secret filter.
- **GNS3 3.1 node automation and credential metadata.** Top-level
  `netmiko_device_type`, `default_username`, and `default_password` are not
  exported: they are excluded from the node key allowlist and dropped by the
  known-node property allowlists. For unknown/appliance node types they pass
  through the generic app-only/secret filter, which still removes
  `default_password` because it is credential-shaped.
- **Docker `console_vnc_port`.** GNS3 2.2 and 3.1 Docker node schemas have no
  equivalent: it is the port of a VNC server inside the container, not a GNS3
  node property. Exported files omit it, and importing such a project resets it
  to `null`. Configure it again after import if the lab relies on browser VNC.
- **Runtime state.** Container IDs, process IDs, overlays, console ports, and
  other `runtime_*` fields are recreated by the receiving controller. App-only
  derived fields such as `ports_count`, `nat_interface`, and
  `disk_images_to_reset` are not GNS3 schema fields and are not exported.
