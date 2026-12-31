import math
import time

def bench_primes(limit):
    sieve = [1] * (limit + 1)
    p = 2
    while p * p <= limit:
        if sieve[p] == 1:
            m = p * p
            while m <= limit:
                sieve[m] = 0
                m += p
        p += 1
    count = 0
    for j in range(2, limit + 1):
        if sieve[j] == 1:
            count += 1
    return count

def bench_float(iters):
    acc = 0.0
    x = 0.0001
    step = 0.0000001
    i = 0
    while i < iters:
        acc += (x * x + 1.0) / (x + 1.0)
        x += step
        i += 1
    return math.floor(acc)

def bench_arc_churn(iters):
    total = 0
    i = 0
    while i < iters:
        s = "item_" + str(i)
        total += len(s)
        i += 1
    return total

t0 = time.perf_counter() * 1000.0
p1 = bench_primes(200000)
p2 = bench_primes(200000)
p3 = bench_primes(200000)
p4 = bench_primes(200000)
p5 = bench_primes(200000)
t1 = time.perf_counter() * 1000.0

fsum = bench_float(10000000)
t2 = time.perf_counter() * 1000.0

alen = bench_arc_churn(50000)
t3 = time.perf_counter() * 1000.0

print("LANG=Python")
print(f"PRIMES_CHECKSUM={p1+p2+p3+p4+p5} TIME_MS={math.floor(t1 - t0)}")
print(f"FLOAT_CHECKSUM={fsum} TIME_MS={math.floor(t2 - t1)}")
print(f"ARC_CHECKSUM={alen} TIME_MS={math.floor(t3 - t2)}")
print(f"TOTAL_MS={math.floor(t3 - t0)}")
