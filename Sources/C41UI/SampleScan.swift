// swift-format-ignore-file
import Foundation

enum SampleScan {
    static let data = Data(
        base64Encoded:
            "iVBORw0KGgoAAAANSUhEUgAAAQAAAADACAIAAABkjyoxAAAHOUlEQVR4nO2cUW4cOQxEWUaukJ89YU6e" +
            "nwFyhN2FggUWAeiGOC1ZbPIVEP/Eqrg5rCJLGc+31+unAdAVH6d/AABOAgGA1kAAoDUQAGgNBABaAwGA" +
            "1kAAoDW+ffYX37//JTOZJr9+jK+z3yzT7++Hn/rY1/TPr9ePmABM//2Z/hr65v//Dfipj31F/1hUADQ0" +
            "glctwwoJ4EObfyb4qY++sH+iAmAFOu9Y8Nu5FWhMABydiad3BZytf6ICIAOsrz6ObkfrExIAGaC4I3bj" +
            "90EGwNHVY+JFBUAGKO6I3fh9kAHSOhb8trv7WYFoOGsjyKgAWIEeNuLhN1agSo4Fvx1dgbgGXfwC4Og6" +
            "Wp+oAMYpHAtH142GS9U/UQGQAXD0UhPPB9egaR0Lfju6ApEBijtiN34fZAAcVz0mXlgAT39g+KmPrruf" +
            "FajSiIdfSwUwTuG4TCS9K8hs/RMVANegOG6pieSDDJDWseC33d1PBsjsWPDbUQGMUzgWjq4bDZeqf6IC" +
            "IAPg6KUmkg8yQFrHgt+OrkC8FaK4I3bj90EGwHHVY+KFBfD0B4af+ui6+1mBKo14+LVUAOMUjstE0ruC" +
            "zNY/UQFwDYrjlppIPsgAaR0Lftvd/WSAzI4Fvx0VwDiFY+HoutFwqfonKgAyAI5eaiL5IAOkdSz4jRWI" +
            "hkAwWmQo0QnACvSwEQ+/sQIxMZgYmrd/rkFxXLWZSFEBjFOENkKtbjRcqv6JCoAMUNwRu/H74Bo0rWPB" +
            "b7u7nwyQ2bHgt6MCGKdwLBxdNxouVf+EBfD0B4af+ui6+1mBWFHUZoWLCoAViIlUaqL64Bo0rWPBrw2a" +
            "mRcAGaC4Izbkd8AHY+G41mMiRQWgAoqHn/roWgNkgLSOBb82eOK8AMgA66vPRLKj9QkJgA/HXfwC4Og6" +
            "Wp+oAMYpHAtH142GS9U/YQE8/YHhpz667n5WIFYUtVkRowJgBWIilZqoPrgGTetY8GuDZuYFQAYo7ogN" +
            "+R1wDYrjWo+JFBWACigefuqjaw2QAdI6Fvza4InzAiADrK8+E8mO1icmAF4wGtoKCT4qAD4YixWl1Arn" +
            "gxUorWPBb0dXIN4NWtwRu/H7IAPguOox8aICIAMUd8Ru/D7IAGkdC37b3f1kgMyOBb8dFcA4hWPh6LrR" +
            "cKn6JyoAMgCOXmoi+SADpHUs+I0ViIZAMFpkKNEJwAr0sBEPv7ECMTGYGJq3f65BcVy1mUhRAYxThDZC" +
            "rW40XKr+iQqADFDcEbvx++AaNK1jwW+7u58MkNmx4LejAhincCwcXTcaLlX/hAXw9AeGn/rouvtZgVhR" +
            "1GaFiwqAFYiJVGqi+uAaNK1jwa8NmpkXABmguCM25HfAp0LguNZjIkUFoAKKh5/66FoDZIC0jgW/Nnji" +
            "vADIAOurz0Syo/WJCYAXjIa2QoKPCoB3g7KilFrhfLACpXUs+O3oCsSH4xZ3xG78PsgAOK56TLyoAMgA" +
            "xR2xG78PMkBax4Lfdnc/GSCzY8FvRwUwTuFYOLpuNFyq/okKgAyAo5eaSD7IAGkdC35jBaIhEIwWGUp0" +
            "ArACPWzEw2+sQEwMJobm7Z9rUBxXbSZSVADjFKGNUKsbDZeqf6ICIAMUd8Ru/D64Bk3rWPDb7u4nA2R2" +
            "LPjtqADGKRwLR9eNhkvVP2EBPP2B4ac+uu5+ViBWlD4rXFQArEBMpFIT1QfXoGkdC35t0My8AMgAxR2x" +
            "Ib8DPhUCx7UeEykqABVQPPzUR9caIAOkdSz4tcET5wVABlhffSaSHa1PSAB8MtziFwBH19H6RAUwTuFY" +
            "OLpuNFyq/gkL4OkPDD/10XX3swKxoqjNihgVACsQE6nURPXBNWhax4JfGzQzLwAyQHFHbMjvgGtQHNd6" +
            "TKSoAFRA8fBTH11rgAyQ1rHg1wZPnBcAGWB99ZlIdrQ+MQHwgtHQVkjwUQHwwVisKKVWOB+sQGkdC347" +
            "ugLxbtDijtiN3wcZAMdVj4kXFQAZoLgjduP3QQZI61jw2+7uJwNkdiz4bWl9/gkKYJzCsXB0vdtw2fon" +
            "LICnPzD81Ed/9k9IAFyDLm4gViAdrU9UAKxATKRSE9UH16A4unpMvKgAyADFHbEhvwMyQFrHgt+OCkAF" +
            "FA8/9dG1BsgAOK56TLyoAMgA66vPRLKj9QkJgP8HKO6I3fh9kAFwdPWYeGEBPP2B4ac+uu5+VqBKIx5+" +
            "LRXAOIXjMpH0riCz9U9UAPxGGI5baiL5IAOkdSz4bXf3kwEyOxb8trI+/u/DkAFwXOsxkcICIAPg6JUm" +
            "0t/mggyQ1bHgX18fB1yD0nDqIfioAFiBnjXi4V8sAN4KUdwRG/I74N2gOK71mEhRAaiA4uGnPrrWABkg" +
            "rWPBrw2eOC8AMsD66jOR7Gh9QgLgN8IWvwA4uo7WJyqAcQrHwtF1o+FS9c8nbf56/fxUAwBUx8fpHwCA" +
            "k0AAoDUQAGgNBABaAwGA1kAAoDUQALDO+BeoNWahoFuEigAAAABJRU5ErkJggg=="
    ) ?? Data()
}
