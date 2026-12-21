const crypto = require('crypto');
exports.seed = crypto.createHash('sha256').digest('hex');

exports.repeatHash = function (text, count) {
    // Shadow the hoisted import so this require goes through the wrapper.
    const crypto = require('crypto');
    for (let i = 0; i < count; i++) {
        text = crypto.createHash('sha256').update(text).digest('hex');
    }
    return text;
};
