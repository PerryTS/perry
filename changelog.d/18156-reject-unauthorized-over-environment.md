`https` requests: `rejectUnauthorized` wins over `NODE_TLS_REJECT_UNAUTHORIZED=0`, as in Node. The variable switched the check of certificates off even with `rejectUnauthorized: true`.
