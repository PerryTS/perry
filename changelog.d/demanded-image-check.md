- feat(container): `PERRY_CONTAINER_VERIFY_IMAGES=1` covers every image, also those of a compose
  stack and of a workload graph, and nothing of a stack starts when one image fails. A container
  starts from the digest that was checked. The value `warn` is gone: a value that Perry does not
  know is an error. The check is off by default, as before.
- fix(container): the check accepts the present signer of the Chainguard images.
