// Apply the saved appearance before first paint (no light/dark flash).
(function () {
  try {
    var q = new URLSearchParams(window.location.search).get("appearance");
    var a = q === "light" || q === "dark" || q === "system" ? q : localStorage.getItem("unifymem.appearance") || "system";
    var dark = a === "dark" || (a === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
    if (dark) document.documentElement.classList.add("dark");
    if (localStorage.getItem("unifymem.reduceMotion") === "1") document.documentElement.classList.add("reduce-motion");
  } catch (e) {}
})();
