Directory: `concepts/`

# Term

* [Attested Computation](attested-computation.md) - A concept carrying a sanctioned way to compute a value, so a consumer can confirm a value was produced by running it.
* [Concept](concept.md) - One unit of knowledge in a bundle: a markdown file whose frontmatter has a non-empty type.
* [Federation](federation.md) - Several AI-XF bundles consumed together, each with a namespace, resolving references in one defined order.
* [JSON-LD context](jsonld-context.md) - The @context that maps frontmatter keys to the OKF, AI-XF and extension IRIs, generated from the LinkML schemas.
* [Knowledge bundle](knowledge-bundle.md) - A self-contained directory of OKF concepts, reserved files and assets: the unit of distribution.
* [OCI artifact](oci-artifact.md) - Content distributed through an OCI registry and addressed by the digest of its manifest.
* [Referrer](referrer.md) - An OCI artifact whose subject field names another manifest, such as a validation report, signature or SBOM about a bundle.
* [sha512 digest](sha512-digest.md) - The content address akb uses for bundle artifacts: sha512 over the exact bytes of a layer, config or manifest.
* [Tombstone](tombstone.md) - A retired concept kept as status deprecated with a pointer to its successor, instead of being deleted.
* [Trust tier](trust-tier.md) - A derived level — unverified, machine-confirmed or human-reviewed — computed from current verification events.
* [Typed link](typed-link.md) - An AI-XF links entry with a rel and a target, mirrored by a plain markdown body link.
