// Runs before the page draws, so a chosen theme never flashes the other one first.
(function () {
  var root = document.documentElement;
  try {
    var theme = localStorage.getItem("keystead-theme");
    if (theme === "light" || theme === "dark") root.setAttribute("data-theme", theme);
  } catch (e) {}
  // Motion and other touches start hidden only when script runs. If site.js never arrives,
  // show everything anyway.
  root.classList.add("js");
  setTimeout(function () {
    if (!window.keysteadReady) root.classList.remove("js");
  }, 2500);
})();
