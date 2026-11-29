// The Gram matrix contains pairwise dot products of the original group centers.
function makePlane(gram, [a, b, c]) {
  const aa = gram[a][a], ab = gram[a][b], ac = gram[a][c];
  const bx = Math.sqrt(Math.max(0, gram[b][b] - 2 * ab + aa));
  const c2 = Math.max(0, gram[c][c] - 2 * ac + aa);
  if (bx < 1e-7 || c2 < 1e-14) return null;
  const cx = (gram[b][c] - ab - ac + aa) / bx;
  const cy = Math.sqrt(Math.max(0, c2 - cx * cx));
  if (cy / Math.sqrt(c2) < 0.01) return null;

  // A is the origin. The x axis follows A→B; from A→C we subtract
  // the x component to get the perpendicular y axis.
  return {
    anchors: [{x: 0, y: 0}, {x: bx, y: 0}, {x: cx, y: cy}],
    project(dots, norm) {
      const x = (dots[b] - dots[a] - ab + aa) / bx;
      const y = (dots[c] - dots[a] - ac + aa - cx * x) / cy;
      const distance = Math.sqrt(Math.max(0, norm - 2 * dots[a] + aa - x * x - y * y));
      return {x, y, distance};
    },
  };
}
