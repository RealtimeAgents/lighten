// Made by realtime-agent-ui/src/brand/make.py from menubar.svg beside it: change that one.
import CoreGraphics

/// The plain bolt, in a square of 18 points with y going down.
func menuBarBolt() -> CGPath {
    let path = CGMutablePath()
    path.move(to: CGPoint(x: 12.325, y: 1.114))
    path.addCurve(to: CGPoint(x: 12.547, y: 1.092), control1: CGPoint(x: 12.384, y: 1.054), control2: CGPoint(x: 12.477, y: 1.045))
    path.addCurve(to: CGPoint(x: 12.606, y: 1.307), control1: CGPoint(x: 12.616, y: 1.14), control2: CGPoint(x: 12.641, y: 1.231))
    path.addLine(to: CGPoint(x: 10.027, y: 7.04))
    path.addCurve(to: CGPoint(x: 10.05, y: 7.333), control1: CGPoint(x: 9.984, y: 7.135), control2: CGPoint(x: 9.993, y: 7.246))
    path.addCurve(to: CGPoint(x: 10.308, y: 7.474), control1: CGPoint(x: 10.106, y: 7.421), control2: CGPoint(x: 10.204, y: 7.474))
    path.addLine(to: CGPoint(x: 14.306, y: 7.474))
    path.addCurve(to: CGPoint(x: 14.691, y: 7.736), control1: CGPoint(x: 14.476, y: 7.474), control2: CGPoint(x: 14.628, y: 7.578))
    path.addCurve(to: CGPoint(x: 14.591, y: 8.19), control1: CGPoint(x: 14.754, y: 7.893), control2: CGPoint(x: 14.714, y: 8.073))
    path.addLine(to: CGPoint(x: 5.628, y: 16.675))
    path.addCurve(to: CGPoint(x: 5.411, y: 16.692), control1: CGPoint(x: 5.569, y: 16.731), control2: CGPoint(x: 5.478, y: 16.738))
    path.addCurve(to: CGPoint(x: 5.347, y: 16.484), control1: CGPoint(x: 5.343, y: 16.646), control2: CGPoint(x: 5.317, y: 16.56))
    path.addLine(to: CGPoint(x: 7.51, y: 11.043))
    path.addCurve(to: CGPoint(x: 7.48, y: 10.766), control1: CGPoint(x: 7.546, y: 10.951), control2: CGPoint(x: 7.535, y: 10.848))
    path.addCurve(to: CGPoint(x: 7.234, y: 10.636), control1: CGPoint(x: 7.425, y: 10.685), control2: CGPoint(x: 7.333, y: 10.636))
    path.addLine(to: CGPoint(x: 3.774, y: 10.636))
    path.addCurve(to: CGPoint(x: 3.434, y: 10.41), control1: CGPoint(x: 3.626, y: 10.636), control2: CGPoint(x: 3.491, y: 10.547))
    path.addCurve(to: CGPoint(x: 3.513, y: 10.01), control1: CGPoint(x: 3.377, y: 10.273), control2: CGPoint(x: 3.408, y: 10.115))
    path.addLine(to: CGPoint(x: 12.325, y: 1.114))
    path.closeSubpath()
    return path
}
