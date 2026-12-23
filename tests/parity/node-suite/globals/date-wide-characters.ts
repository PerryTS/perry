// Date strings with characters of several bytes are no dates.
for (const text of ["12月23日", "2026年12月23日", "😀x", "Déc", "2026-1月", "2026-12-2日", "2026-1é", "2026/12月/23", "2026-01-01T00:00:00+1日", "2026-12-23 10:00 +1é1", "2026/12/23 10:00 +1é1"]) {
  console.log(text, new Date(text).getTime(), Date.parse(text));
}
