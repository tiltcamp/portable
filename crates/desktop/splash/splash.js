// The app reports a problem by putting it in the address.
function show() {
  const problem = decodeURIComponent(location.hash.slice(1));
  document.getElementById("status").textContent = problem ? `Portable couldn't start: ${problem}` : "Starting…";
  document.getElementById("retry").hidden = !problem;
}
addEventListener("hashchange", show);
show();
