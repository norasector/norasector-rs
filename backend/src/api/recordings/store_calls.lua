-- KEYS[1] stores the revision and JSON by timestamp. The sorted set only
-- stores identifiers. Read and update each pair atomically.
local rows, ids = KEYS[1], KEYS[1] .. ':order'
local mode, expected, nextRev, cap = ARGV[1], ARGV[2], ARGV[3], tonumber(ARGV[4])
local rev = redis.call('HGET', rows, 'rev') or ''
local n = redis.call('ZCARD', ids)

if mode == 'fill' then
    if rev ~= expected then return end
    -- This is a fresh prefix from PostgreSQL. Replace only on a cache miss.
    redis.call('DEL', rows, ids)
    for i = 5, #ARGV, 2 do
        redis.call('ZADD', ids, ARGV[i], ARGV[i])
        redis.call('HSET', rows, ARGV[i], ARGV[i + 1])
    end
elseif rev ~= expected or redis.call('HLEN', rows) ~= n + 1 then
    -- Two writers raced or a key was evicted. Refill from SQL on demand.
    redis.call('DEL', rows, ids)
elseif n > 0 then
    local ts = ARGV[5]
    local oldest = redis.call('ZRANGE', ids, 0, 0)[1]
    -- Don't introduce a gap when a transcript arrives for an older page.
    if tonumber(ts) >= tonumber(oldest) then
        redis.call('ZADD', ids, ts, ts)
        redis.call('HSET', rows, ts, ARGV[6])
        local extra = redis.call('ZCARD', ids) - cap
        if extra > 0 then
            for _, old in ipairs(redis.call('ZRANGE', ids, 0, extra - 1)) do
                redis.call('HDEL', rows, old)
            end
            redis.call('ZREMRANGEBYRANK', ids, 0, extra - 1)
        end
    end
end
redis.call('HSET', rows, 'rev', nextRev)
redis.call('EXPIRE', rows, 600)
redis.call('EXPIRE', ids, 600)

-- Publish the same five-call message without a second read and another
-- encode/decode cycle. A cold cache falls back to the normal SQL path.
if mode == 'update' and redis.call('ZCARD', ids) >= 5 then
    local latest = redis.call('ZREVRANGE', ids, 0, 4)
    local values = redis.call('HMGET', rows, unpack(latest))
    redis.call('PUBLISH', ARGV[7], '[' .. table.concat(values, ',') .. ']')
    return 1
end
return 0
