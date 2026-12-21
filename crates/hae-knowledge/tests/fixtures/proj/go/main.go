package main

import "fmt"

type Server struct{}

func (s *Server) Start() {
	run()
}

func run() {
	fmt.Println("up")
}
