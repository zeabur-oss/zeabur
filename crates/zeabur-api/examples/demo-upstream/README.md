# Upstream answers

What the services that the demo plays really answer. The tests of `demo.rs` check that the demo's
answers have no field and no type that these lack.

- `github.json`: the examples of GitHub's
  [REST API description](https://github.com/github/rest-api-description) (MIT), without most URLs.
- `prometheus.json`: the examples of
  [Prometheus' HTTP API](https://prometheus.io/docs/prometheus/latest/querying/api/) (Apache-2.0).
- `s3.xml`: the elements that S3 documents for
  [ListObjectsV2](https://docs.aws.amazon.com/AmazonS3/latest/API/API_ListObjectsV2.html),
  [CopyObject](https://docs.aws.amazon.com/AmazonS3/latest/API/API_CopyObject.html) and
  [DeleteObjects](https://docs.aws.amazon.com/AmazonS3/latest/API/API_DeleteObjects.html).
