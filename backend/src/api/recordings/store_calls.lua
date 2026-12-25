-- One ordered timestamp index and one payload hash per channel. Only
-- background backfills and committed writes populate the cache.
local rows, ids = KEYS[1], KEYS[1] .. ':order'
local mode, expected, nextRev, cap, topic = ARGV[1], ARGV[2], ARGV[3], tonumber(ARGV[4]), ARGV[5]
local rev = redis.call('HGET', rows, 'rev') or ''
-- The single preview event bridge applies committed rows in order. API
-- writers and snapshots retry from PostgreSQL if another writer won.
if mode ~= 'merge' and rev ~= expected then return 0 end
if mode == 'replace' then
    redis.call('DEL', rows, ids)
elseif mode == 'update' then
    local n = redis.call('ZCARD', ids)
    if n == 0 or redis.call('HLEN', rows) ~= n + 1 then return 0 end
end
for i = 6, #ARGV, 2 do
    redis.call('ZADD', ids, ARGV[i], ARGV[i])
    redis.call('HSET', rows, ARGV[i], ARGV[i+1])
end
local extra = redis.call('ZCARD', ids) - cap
if extra > 0 then
    for _, old in ipairs(redis.call('ZRANGE', ids, 0, extra-1)) do
        redis.call('HDEL', rows, old)
    end
    redis.call('ZREMRANGEBYRANK', ids, 0, extra-1)
end
redis.call('HSET', rows, 'rev', nextRev)
if topic ~= '' then
    local latest = redis.call('ZREVRANGE', ids, 0, 4)
    if #latest > 0 then
        local values = redis.call('HMGET', rows, unpack(latest))
        redis.call('PUBLISH', topic, '[' .. table.concat(values, ',') .. ']')
    end
end
return 1
