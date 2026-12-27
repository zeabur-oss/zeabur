# zeabur-release

The versioned desired state of one template installation. A revision carries
the rendered base, JSON patches, inputs, references to generated keys and a
digest of the composed objects. It never contains generated credentials.
The API stores the compressed revision in an immutable Secret and uses a
ConfigMap as a compare-and-swap index. This crate performs no cluster I/O.

Revision numbers increase, also on rollback. The index is written before the
revision's objects, so the active revision can be partly applied, and the next
upgrade or rollback starts from it. The write is conditional: of two upgrades
planned from one revision, the second is refused.
