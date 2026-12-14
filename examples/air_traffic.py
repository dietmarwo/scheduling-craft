import scheduling_craft as sc

def example():
    flight = dict(origin=0, destination=1, requested=0, duration=1, shortest=1,
                  longest=2, delays=[1,1], costs=[1.,1.2])
    return sc.terminal.AirTraffic(flights=[flight, flight.copy()], displacement=0,
        aircraft=[], passengers=[], rho=0.67, envelopes=[[[[1,0,2]], [[1,0,1]]], [[[0,1,2]]]],
        scenarios=[dict(probability=0.5, condition=[[c]*4,[0]*4]) for c in (0,1)])

if __name__ == "__main__":
    p = example()
    r = sc.solve(p)
    assert sc.check(p,r.solution).feasible
    print(r.objective, r.solution)
