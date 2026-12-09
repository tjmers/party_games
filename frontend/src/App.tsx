import { Link, Route, Routes } from "react-router-dom";
import { Centered } from "./components/ui";
import PlayerScreen from "./games/imposter/PlayerScreen";
import TvScreen from "./games/imposter/TvScreen";
import Home from "./pages/Home";
import Join from "./pages/Join";

export default function App() {
  return (
    <Routes>
      <Route path="/" element={<Home />} />
      <Route path="/join/:gameId" element={<Join />} />
      <Route path="/play/:gameId" element={<PlayerScreen />} />
      <Route path="/tv/:gameId" element={<TvScreen />} />
      <Route
        path="*"
        element={
          <Centered>
            <h1>Page not found</h1>
            <Link to="/">Back home</Link>
          </Centered>
        }
      />
    </Routes>
  );
}
