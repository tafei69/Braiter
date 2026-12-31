function benchPrimes(limit) {
  const sieve = new Array(limit + 1).fill(1);
  let p = 2;
  while (p * p <= limit) {
    if (sieve[p] === 1) {
      let m = p * p;
      while (m <= limit) {
        sieve[m] = 0;
        m += p;
      }
    }
    p += 1;
  }
  let count = 0;
  for (let j = 2; j <= limit; j++) {
    if (sieve[j] === 1) count += 1;
  }
  return count;
}

function benchFloat(iters) {
  let acc = 0.0;
  let x = 0.0001;
  const step = 0.0000001;
  let i = 0;
  while (i < iters) {
    acc += (x * x + 1.0) / (x + 1.0);
    x += step;
    i += 1;
  }
  return Math.floor(acc);
}

function benchArcChurn(iters) {
  let total = 0;
  let i = 0;
  while (i < iters) {
    const s = "item_" + String(i);
    total += s.length;
    i += 1;
  }
  return total;
}

const t0 = performance.now();
const p1 = benchPrimes(200000);
const p2 = benchPrimes(200000);
const p3 = benchPrimes(200000);
const p4 = benchPrimes(200000);
const p5 = benchPrimes(200000);
const t1 = performance.now();

const fsum = benchFloat(10000000);
const t2 = performance.now();

const alen = benchArcChurn(50000);
const t3 = performance.now();

console.log("LANG=JS");
console.log(`PRIMES_CHECKSUM=${p1+p2+p3+p4+p5} TIME_MS=${Math.floor(t1 - t0)}`);
console.log(`FLOAT_CHECKSUM=${fsum} TIME_MS=${Math.floor(t2 - t1)}`);
console.log(`ARC_CHECKSUM=${alen} TIME_MS=${Math.floor(t3 - t2)}`);
console.log(`TOTAL_MS=${Math.floor(t3 - t0)}`);
