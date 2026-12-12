# zeabur-release

The versioned desired state of one template installation. A revision carries
the rendered base, JSON patches, inputs, references to generated keys and a
digest of the composed objects. It never contains generated credentials.
The API stores the compressed revision in an immutable Secret and uses a
ConfigMap as a compare-and-swap index. This crate performs no cluster I/O.

Revision numbers increase even on rollback. A failed attempt leaves the
active number unchanged. An unfinished attempt blocks concurrent writers.
